//! The single-owner worker app service.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;

use lattice_app_host::AppHost;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter, RpcError};
use lattice_sync_channel::{OwnerChannel, OwnerPump, OwnerRouter, SyncChannelError};
use lattice_wasm_runtime::{PROC_HOST_QUEUE_LEN, ProcessEvent, parse_app_intent_method};
use tokio::sync::mpsc;

use crate::instance::{
    Entropy, INSTANCE_RPC_QUEUE_LEN, InstanceRequest, os_entropy, register_handlers, settle,
};
use crate::intent::{APP_INTENT_QUEUE_LEN, IntentRequest, register_handler};
use crate::intent_stream;

/// Work performed by one [`AppService::pump`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServicePump {
    /// Intent calls answered or reset.
    pub intents: usize,
    /// Process events delivered to runners.
    pub process_events: usize,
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

/// One queued per-instance transaction (WH-54).
enum WorkItem {
    Intent(IntentRequest),
    Process(ProcessEvent),
}

/// Worker binding of one [`AppHost`] to app intent RPC, process events, and
/// sync channels.
///
/// Intents and journal process events share one bounded per-instance FIFO
/// (`PROC_HOST_QUEUE_LEN`). A full queue resets a new one-shot intent as
/// unserved and pauses process journal reads (WH-54). Intent channel frames
/// wait for a place instead (WH-115, WH-116).
pub struct AppService {
    host: AppHost,
    router: OwnerRouter,
    intents: mpsc::Receiver<IntentRequest>,
    sender: mpsc::Sender<IntentRequest>,
    pending: Option<IntentRequest>,
    instance_calls: mpsc::Receiver<InstanceRequest>,
    instance_sender: mpsc::Sender<InstanceRequest>,
    pending_instance: Option<InstanceRequest>,
    work: BTreeMap<String, VecDeque<WorkItem>>,
    work_ready: VecDeque<String>,
    /// Channel intents waiting for a FIFO place, at most one channel window
    /// each (WH-114, WH-116).
    held: BTreeMap<String, VecDeque<IntentRequest>>,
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
            work: BTreeMap::new(),
            work_ready: VecDeque::new(),
            held: BTreeMap::new(),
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
    pub fn register<S>(&self, router: &mut MethodRouter<S>)
    where
        S: ReliableSendStream + 'static,
    {
        register_handler(router, self.sender.clone());
        register_handlers(router, &self.instance_sender);
    }

    /// Accepts one inbound sync channel and returns its explicit driver.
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

    /// Serves one inbound intent channel until the deck finishes it; run
    /// the future on the caller's executor and keep pumping.
    ///
    /// # Errors
    ///
    /// The channel is not the intent channel, or it failed.
    pub fn accept_intents<S, R>(
        &self,
        channel: Channel<S, R>,
    ) -> impl Future<Output = Result<(), RpcError>> + use<S, R>
    where
        S: ReliableSendStream,
        R: ReliableRecvStream,
    {
        intent_stream::serve(channel, self.sender.clone())
    }

    /// Whether the per-instance queue for `iid` can accept one process event.
    pub fn can_accept_process_event(&self, iid: &str) -> bool {
        self.work
            .get(iid)
            .is_none_or(|queue| queue.len() < PROC_HOST_QUEUE_LEN)
    }

    /// Enqueues one journal process event behind any earlier work for `iid`
    /// (WH-54). Callers check [`Self::can_accept_process_event`] first.
    pub fn enqueue_process_event(&mut self, iid: String, event: ProcessEvent) {
        if !self.can_accept_process_event(&iid) {
            return;
        }
        self.push_work(iid, WorkItem::Process(event));
    }

    /// Drops queued process events from the per-instance FIFOs when a daemon
    /// disconnect invalidates pre-disconnect subscription cursors (LD-29).
    pub fn clear_process_events(&mut self) {
        for queue in self.work.values_mut() {
            queue.retain(|item| matches!(item, WorkItem::Intent(_)));
        }
        self.work.retain(|_, queue| !queue.is_empty());
        self.work_ready.retain(|iid| self.work.contains_key(iid));
        let held: Vec<String> = self.held.keys().cloned().collect();
        for iid in held {
            self.admit_held(&iid);
        }
    }

    /// Routes owner outputs to sync channel queues without running new work.
    ///
    /// # Errors
    ///
    /// A sync routing failure of [`OwnerRouter::pump`].
    pub fn route_sync(&mut self) -> Result<(), SyncChannelError> {
        self.router.pump(self.host.owner_mut())?;
        Ok(())
    }

    /// Answers queued intents, process events, and instance calls, and routes
    /// sync traffic; never blocks.
    ///
    /// Intents and process events are drained into bounded per-instance FIFO
    /// queues and executed in queue order. At most
    /// `APP_INTENT_QUEUE_LEN + PROC_HOST_QUEUE_LEN` work items run per pump.
    ///
    /// # Errors
    ///
    /// A sync routing failure of [`OwnerRouter::pump`].
    pub fn pump(&mut self) -> Result<ServicePump, SyncChannelError> {
        let mut pump = ServicePump::default();
        pump.add_sync(self.router.pump(self.host.owner_mut())?);
        self.collect_intents(&mut pump);
        self.run_work(&mut pump)?;
        while pump.instance_calls < INSTANCE_RPC_QUEUE_LEN {
            let Some(request) = self.next_instance_call() else {
                break;
            };
            self.answer_instance_call(request, &mut pump)?;
            pump.instance_calls = pump.instance_calls.saturating_add(1);
        }
        Ok(pump)
    }

    fn collect_intents(&mut self, pump: &mut ServicePump) {
        let mut collected = 0_usize;
        while collected < APP_INTENT_QUEUE_LEN {
            let Some(request) = self.next_intent() else {
                break;
            };
            collected = collected.saturating_add(1);
            let iid = parse_app_intent_method(&request.method)
                .ok()
                .map(|parsed| parsed.iid.as_str().to_owned());
            match iid {
                Some(iid) if request.streamed => self.admit_streamed(iid, request),
                Some(iid) if self.can_accept_process_event(&iid) => {
                    self.push_work(iid, WorkItem::Intent(request));
                }
                _ => {
                    drop(request.reply.send(None));
                    pump.intents = pump.intents.saturating_add(1);
                }
            }
        }
    }

    /// Queues a channel intent behind the ones already held for `iid`.
    fn admit_streamed(&mut self, iid: String, request: IntentRequest) {
        self.held.entry(iid.clone()).or_default().push_back(request);
        self.admit_held(&iid);
    }

    /// Moves held channel intents into the FIFO while it holds under half of
    /// its bound, leaving room for process events (WH-115).
    fn admit_held(&mut self, iid: &str) {
        while self
            .work
            .get(iid)
            .is_none_or(|queue| queue.len() < PROC_HOST_QUEUE_LEN / 2)
        {
            let Some(request) = self.held.get_mut(iid).and_then(VecDeque::pop_front) else {
                break;
            };
            self.push_work(iid.to_owned(), WorkItem::Intent(request));
        }
        if self.held.get(iid).is_some_and(VecDeque::is_empty) {
            self.held.remove(iid);
        }
    }

    fn push_work(&mut self, iid: String, item: WorkItem) {
        let queue = self.work.entry(iid.clone()).or_default();
        let was_empty = queue.is_empty();
        queue.push_back(item);
        if was_empty {
            self.work_ready.push_back(iid);
        }
    }

    fn run_work(&mut self, pump: &mut ServicePump) -> Result<(), SyncChannelError> {
        let mut budget = APP_INTENT_QUEUE_LEN.saturating_add(PROC_HOST_QUEUE_LEN);
        while budget > 0 {
            let Some((iid, item)) = self.pop_work() else {
                break;
            };
            budget = budget.saturating_sub(1);
            self.execute_work(&iid, item, pump)?;
        }
        Ok(())
    }

    fn pop_work(&mut self) -> Option<(String, WorkItem)> {
        loop {
            let iid = self.work_ready.pop_front()?;
            let Some(queue) = self.work.get_mut(&iid) else {
                continue;
            };
            let item = queue.pop_front();
            if !queue.is_empty() {
                self.work_ready.push_back(iid.clone());
            } else {
                self.work.remove(&iid);
            }
            self.admit_held(&iid);
            if let Some(item) = item {
                return Some((iid, item));
            }
        }
    }

    fn execute_work(
        &mut self,
        iid: &str,
        item: WorkItem,
        pump: &mut ServicePump,
    ) -> Result<(), SyncChannelError> {
        match item {
            WorkItem::Intent(request) => {
                let result = self
                    .host
                    .handle_app_call(&request.method, &request.payload)
                    .map(bytes::Bytes::from);
                pump.add_sync(self.router.pump(self.host.owner_mut())?);
                drop(request.reply.send(result));
                pump.intents = pump.intents.saturating_add(1);
            }
            WorkItem::Process(event) => {
                let _outcome = self.host.handle_process_event(iid, &event);
                pump.add_sync(self.router.pump(self.host.owner_mut())?);
                pump.process_events = pump.process_events.saturating_add(1);
            }
        }
        Ok(())
    }

    /// Answers one instance call after its commit is routed; see
    /// [`settle`] for the close order and routing failures.
    fn answer_instance_call(
        &mut self,
        request: InstanceRequest,
        pump: &mut ServicePump,
    ) -> Result<(), SyncChannelError> {
        let router = &mut self.router;
        settle(&mut self.host, &mut self.entropy, request, |host| {
            pump.add_sync(router.pump(host.owner_mut())?);
            Ok(())
        })
    }

    /// Resolves when [`Self::pump`] has work: queued intent, process event,
    /// instance call, or sync event.
    pub async fn ready(&mut self) {
        if self.pending.is_some() || self.pending_instance.is_some() || !self.work_is_empty() {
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

    fn work_is_empty(&self) -> bool {
        self.work_ready.is_empty() && self.work.values().all(VecDeque::is_empty)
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
