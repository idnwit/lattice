//! The single-owner worker app service.

use lattice_app_host::AppHost;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter};
use lattice_sync_channel::{OwnerChannel, OwnerPump, OwnerRouter, SyncChannelError};
use tokio::sync::mpsc;

use crate::intent::{APP_INTENT_QUEUE_LEN, IntentRequest, register_handler};

/// Work performed by one [`AppService::pump`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServicePump {
    /// Intent calls answered or reset.
    pub intents: usize,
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
}

impl AppService {
    /// Wraps a host; register packages and start instances through
    /// [`Self::host_mut`].
    pub fn new(host: AppHost) -> Self {
        let (sender, intents) = mpsc::channel(APP_INTENT_QUEUE_LEN);
        Self {
            host,
            router: OwnerRouter::new(),
            intents,
            sender,
            pending: None,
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

    /// Registers the `app` unary prefix on `router`.
    ///
    /// Dispatch accepted calls through that router on any executor; each
    /// handler awaits this service's answer.
    pub fn register<S>(&self, router: &mut MethodRouter<S>)
    where
        S: ReliableSendStream + 'static,
    {
        register_handler(router, self.sender.clone());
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
        Ok(pump)
    }

    /// Resolves when [`Self::pump`] has work: a queued intent or sync event.
    ///
    /// Cancel-safe; local host mutation is the caller's own wakeup.
    pub async fn ready(&mut self) {
        if self.pending.is_some() {
            return;
        }
        tokio::select! {
            biased;
            // The service holds a sender, so the queue never reports closed.
            request = self.intents.recv() => self.pending = request,
            () = self.router.ready() => {}
        }
    }

    fn next_intent(&mut self) -> Option<IntentRequest> {
        self.pending.take().or_else(|| self.intents.try_recv().ok())
    }
}
