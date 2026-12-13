//! The single-owner worker app service.

use bytes::Bytes;
use lattice_app_host::AppHost;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter};
use lattice_sync_channel::{OwnerChannel, OwnerPump, OwnerRouter, SyncChannelError};
use tokio::sync::mpsc;

use lattice_workspace::encode_canonical;

use crate::instance::{
    Entropy, INSTANCE_RPC_QUEUE_LEN, InstanceCall, InstanceRequest, begin_close, create,
    os_entropy, register_handlers,
};
use crate::intent::{APP_INTENT_QUEUE_LEN, IntentRequest, register_handler};

/// Work performed by one [`AppService::pump`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServicePump {
    /// Intent calls answered or reset.
    pub intents: usize,
    /// `instance.create` and `instance.close` calls answered or reset.
    pub instance_calls: usize,
    /// Inbound sync channel events handed to the owner engine.
    pub sync_events: usize,
    /// Owner outputs routed to sync channel drivers.
    pub sync_outputs: usize,
}

impl ServicePump {
    fn add_sync(&mut self, pump: OwnerPump) {
        self.sync_events = self.sync_events.saturating_add(pump.events);
        self.sync_outputs = self.sync_outputs.saturating_add(pump.outputs);
    }
}

/// Worker binding of one [`AppHost`] to app intent RPC and sync channels.
///
/// One owner thread or task holds the service and calls [`Self::pump`] after
/// [`Self::ready`] resolves or after local host mutation. RPC handlers and
/// sync channel drivers reach it only through bounded queues.
pub struct AppService {
    host: AppHost,
    router: OwnerRouter,
    intents: mpsc::Receiver<IntentRequest>,
    sender: mpsc::Sender<IntentRequest>,
    pending: Option<IntentRequest>,
    instance_calls: mpsc::Receiver<InstanceRequest>,
    instance_sender: mpsc::Sender<InstanceRequest>,
    pending_instance: Option<InstanceRequest>,
    entropy: Entropy,
}

impl AppService {
    /// Wraps a host; register packages and start instances through
    /// [`Self::host_mut`]. New pane-mode `iid`s and state-stream
    /// incarnations come from the operating-system random source (SP-73).
    pub fn new(host: AppHost) -> Self {
        Self::with_entropy(host, os_entropy())
    }

    /// Wraps a host with an injected random source for `iid`s and
    /// state-stream incarnations; it must be random, never a per-process
    /// counter (SP-73).
    pub fn with_entropy(host: AppHost, entropy: Entropy) -> Self {
        let (sender, intents) = mpsc::channel(APP_INTENT_QUEUE_LEN);
        let (instance_sender, instance_calls) = mpsc::channel(INSTANCE_RPC_QUEUE_LEN);
        Self {
            host,
            router: OwnerRouter::new(),
            intents,
            sender,
            pending: None,
            instance_calls,
            instance_sender,
            pending_instance: None,
            entropy,
        }
    }

    /// The owned app host.
    pub const fn host(&self) -> &AppHost {
        &self.host
    }

    /// Mutably borrows the host, for example to start an instance.
    ///
    /// Pump afterwards so committed directory and state changes reach
    /// subscribed channels.
    pub fn host_mut(&mut self) -> &mut AppHost {
        &mut self.host
    }

    /// Registers the `app` unary prefix, `instance.create`, and
    /// `instance.close` on `router`.
    ///
    /// Dispatch accepted calls through that router on any executor; each
    /// handler awaits this service's answer.
    pub fn register<S>(&self, router: &mut MethodRouter<S>)
    where
        S: ReliableSendStream + 'static,
    {
        register_handler(router, self.sender.clone());
        register_handlers(router, &self.instance_sender);
    }

    /// Accepts one inbound sync channel and returns its explicit driver.
    ///
    /// The caller runs `serve()` on the executor of its choice.
    ///
    /// # Errors
    ///
    /// [`SyncChannelError::WrongChannelId`] when the channel is not channel-id
    /// zero, or [`SyncChannelError::ChannelIdExhausted`].
    pub fn accept_sync<S, R>(
        &mut self,
        channel: Channel<S, R>,
    ) -> Result<OwnerChannel<S, R>, SyncChannelError>
    where
        S: ReliableSendStream,
        R: ReliableRecvStream,
    {
        self.router.accept_channel(self.host.owner_mut(), channel)
    }

    /// Answers queued intents and routes sync traffic; never blocks.
    ///
    /// Each intent commits inside the host before its answer (WH-39), and its
    /// delta is routed to channel queues before the answer is released. At
    /// most `APP_INTENT_QUEUE_LEN` intents are answered per pump; more stay
    /// queued and keep [`Self::ready`] resolved.
    ///
    /// # Errors
    ///
    /// A sync routing failure of [`OwnerRouter::pump`].
    pub fn pump(&mut self) -> Result<ServicePump, SyncChannelError> {
        let mut pump = ServicePump::default();
        pump.add_sync(self.router.pump(self.host.owner_mut())?);
        while pump.intents < APP_INTENT_QUEUE_LEN {
            let Some(request) = self.next_intent() else {
                break;
            };
            let result = self
                .host
                .handle_intent_method(&request.method, &request.payload);
            pump.add_sync(self.router.pump(self.host.owner_mut())?);
            // A dropped receiver means the caller cancelled; the transaction
            // and its commit stand (WH-41), so nothing is left to do.
            drop(request.reply.send(result));
            pump.intents = pump.intents.saturating_add(1);
        }
        while pump.instance_calls < INSTANCE_RPC_QUEUE_LEN {
            let Some(request) = self.next_instance_call() else {
                break;
            };
            self.answer_instance_call(request, &mut pump)?;
            pump.instance_calls = pump.instance_calls.saturating_add(1);
        }
        Ok(pump)
    }

    /// Answers one instance call after its commit is routed. A close
    /// answers once phase `closing` is committed, then retires the
    /// instance and removes its record (IR-16, IR-17).
    fn answer_instance_call(
        &mut self,
        request: InstanceRequest,
        pump: &mut ServicePump,
    ) -> Result<(), SyncChannelError> {
        let (response, finish) = match request.call {
            InstanceCall::Create(call) => {
                let response = create(&mut self.host, &call, &mut self.entropy);
                (response.map(|ok| encode_canonical(&ok)), None)
            }
            InstanceCall::Close(call) => {
                let (response, finish) = begin_close(&mut self.host, &call);
                (Some(encode_canonical(&response)), finish)
            }
        };
        pump.add_sync(self.router.pump(self.host.owner_mut())?);
        // A dropped receiver means the caller cancelled; the commit stands.
        drop(request.reply.send(response.map(Bytes::from)));
        if let Some(iid) = finish {
            self.host.finish_close(&iid);
            pump.add_sync(self.router.pump(self.host.owner_mut())?);
        }
        Ok(())
    }

    /// Resolves when [`Self::pump`] has work: a queued intent or sync event.
    ///
    /// Cancel-safe; local host mutation is the caller's own wakeup.
    pub async fn ready(&mut self) {
        if self.pending.is_some() || self.pending_instance.is_some() {
            return;
        }
        tokio::select! {
            biased;
            // The service holds both senders, so neither queue reports closed.
            request = self.intents.recv() => self.pending = request,
            request = self.instance_calls.recv() => self.pending_instance = request,
            () = self.router.ready() => {}
        }
    }

    fn next_intent(&mut self) -> Option<IntentRequest> {
        self.pending.take().or_else(|| self.intents.try_recv().ok())
    }

    fn next_instance_call(&mut self) -> Option<InstanceRequest> {
        self.pending_instance
            .take()
            .or_else(|| self.instance_calls.try_recv().ok())
    }
}
