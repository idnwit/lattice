use std::collections::BTreeMap;

use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, SYNC_CHANNEL_ID};
use lattice_sync_owner::{
    ChannelId, JOURNAL_LEN, Owner, OwnerInput, OwnerOutput, REPLICA_QUEUE_LEN,
};
use lattice_sync_replica::RESYNC_MAX_ATTEMPTS;
use lattice_sync_wire::encode_message;
use tokio::sync::{mpsc, oneshot};

use crate::error::SyncChannelError;
use crate::owner_channel::{CloseMode, OwnerChannel, OwnerEvent};

/// Bounded FIFO of already encoded outbound messages for one owner channel.
///
/// The capacity covers `JOURNAL_LEN` catchup deltas, `REPLICA_QUEUE_LEN` live
/// messages, and one additional resync snapshot. Reset is not in this FIFO: it
/// travels on a separate one-shot control signal so it can preempt queued
/// output. Overflow never drops output: the service parks one message per
/// channel and retries it before polling newer owner output.
pub const OWNER_COMMAND_QUEUE_LEN: usize = JOURNAL_LEN + REPLICA_QUEUE_LEN + 1;

/// Bounded service-wide inbound event queue.
///
/// The capacity is one `hello`, the bounded consecutive `resync` burst, and
/// one close (`RESYNC_MAX_ATTEMPTS + 2`). This is burst capacity, not an
/// all-time peer message bound; additional valid input is backpressured rather
/// than queued without limit.
pub const OWNER_EVENT_QUEUE_LEN: usize = RESYNC_MAX_ATTEMPTS as usize + 2;

/// Work performed by one synchronous owner-service pump.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerPump {
    /// Inbound channel events handed to the owner engine.
    pub events: usize,
    /// Owner outputs routed into per-channel command queues.
    pub outputs: usize,
}

struct OwnerRoute {
    commands: mpsc::Sender<Vec<u8>>,
    reset: Option<oneshot::Sender<()>>,
    parked: Option<Vec<u8>>,
    close_after_drain: bool,
}

/// Channel routing for one externally owned sans-IO [`Owner`].
///
/// The router allocates fresh local channel ids and routes bounded queues
/// between accepted [`OwnerChannel`] drivers and the engine. It never owns the
/// engine: the caller owns the [`Owner`] and lends it to
/// [`Self::accept_channel`] and [`Self::pump`]. Always lend the same engine;
/// routes refer to channels opened on it. Like [`crate::OwnerService`], it
/// performs no I/O, starts no thread or task, and shares no mutable state.
pub struct OwnerRouter {
    next_channel: u64,
    events_tx: mpsc::Sender<OwnerEvent>,
    events_rx: mpsc::Receiver<OwnerEvent>,
    peeked_event: Option<OwnerEvent>,
    routes: BTreeMap<ChannelId, OwnerRoute>,
}

impl Default for OwnerRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnerRouter {
    /// Creates a router with no channels.
    #[must_use]
    pub fn new() -> Self {
        let (events_tx, events_rx) = mpsc::channel(OWNER_EVENT_QUEUE_LEN);
        Self {
            next_channel: 1,
            events_tx,
            events_rx,
            peeked_event: None,
            routes: BTreeMap::new(),
        }
    }

    /// Waits until [`Self::pump`] can make progress, so hosts need not poll.
    ///
    /// Resolves when a channel driver delivered an inbound event, or when a
    /// parked output found queue space (it is handed over here). Cancel-safe:
    /// use it as one arm of the host's `select!`, then pump. Output produced
    /// by local `Owner` mutation is the host's own wakeup; pump after it.
    pub async fn ready(&mut self) {
        if self.peeked_event.is_some() {
            return;
        }
        let parked = self
            .routes
            .values_mut()
            .find(|route| route.parked.is_some());
        let Some(route) = parked else {
            self.peeked_event = self.events_rx.recv().await;
            return;
        };
        // Other channels' events stay live while this route waits for space.
        tokio::select! {
            biased;
            event = self.events_rx.recv() => self.peeked_event = event,
            permit = route.commands.reserve() => {
                if let (Ok(permit), Some(command)) = (permit, route.parked.take()) {
                    permit.send(command);
                }
                // A closed queue is detected and closed at the next pump.
            }
        }
    }

    /// Number of live local channel routes.
    #[must_use]
    pub fn channel_count(&self) -> usize {
        self.routes.len()
    }

    /// Accepts one RPC channel-id zero stream and returns its explicit driver.
    ///
    /// A wrong registry id is reset best-effort and rejected. Each accepted
    /// channel receives a fresh monotonic local [`ChannelId`]. The caller owns
    /// the returned driver and must run it to observe transport EOF and writes;
    /// dropping it early closes the route at the next pump, which is shutdown
    /// behavior rather than correct channel serving.
    pub fn accept_channel<S, R>(
        &mut self,
        owner: &mut Owner,
        channel: Channel<S, R>,
    ) -> Result<OwnerChannel<S, R>, SyncChannelError>
    where
        S: ReliableSendStream,
        R: ReliableRecvStream,
    {
        let offered_id = channel.channel_id();
        if offered_id != SYNC_CHANNEL_ID {
            let (mut writer, _reader) = channel.split();
            match writer.reset() {
                // Rejection is already reported by WrongChannelId; reset failure
                // only means the transport closed first.
                Ok(()) | Err(_) => {}
            }
            return Err(SyncChannelError::WrongChannelId {
                channel_id: offered_id,
            });
        }
        let id = self.allocate_channel_id()?;
        let (commands, command_rx) = mpsc::channel(OWNER_COMMAND_QUEUE_LEN);
        let (reset_tx, reset_rx) = oneshot::channel();
        owner.open_channel(id);
        self.routes.insert(
            id,
            OwnerRoute {
                commands,
                reset: Some(reset_tx),
                parked: None,
                close_after_drain: false,
            },
        );
        let (writer, reader) = channel.split();
        Ok(OwnerChannel::new(
            id,
            writer,
            reader,
            self.events_tx.clone(),
            command_rx,
            reset_rx,
        ))
    }

    /// Drains queued inbound events, then routes owner outputs in engine order.
    ///
    /// Input is intentionally pumped before output: a close or peer reset is
    /// therefore observed before newer output is routed. The method is
    /// synchronous and nonblocking. Scheduling and wakeups belong to the host.
    pub fn pump(&mut self, owner: &mut Owner) -> Result<OwnerPump, SyncChannelError> {
        let events = self.pump_inbound(owner)?;
        self.close_disconnected_routes(owner)?;
        let (outputs, exhausted) = self.pump_outbound(owner)?;
        if exhausted {
            self.finish_draining_routes(owner)?;
        }
        Ok(OwnerPump { events, outputs })
    }

    fn allocate_channel_id(&mut self) -> Result<ChannelId, SyncChannelError> {
        let id = ChannelId::new(self.next_channel);
        self.next_channel = self
            .next_channel
            .checked_add(1)
            .ok_or(SyncChannelError::ChannelIdExhausted)?;
        Ok(id)
    }

    fn pump_inbound(&mut self, owner: &mut Owner) -> Result<usize, SyncChannelError> {
        let mut count: usize = 0;
        loop {
            let next = match self.peeked_event.take() {
                Some(event) => Ok(event),
                None => self.events_rx.try_recv(),
            };
            let event = match next {
                Ok(event) => event,
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    return Err(SyncChannelError::ServiceClosed);
                }
            };
            count = count.saturating_add(1);
            match event {
                OwnerEvent::Message { channel, message } => {
                    owner.handle(channel, OwnerInput::Message(message))?;
                }
                OwnerEvent::Closed { channel, mode } => match mode {
                    CloseMode::Abort => self.close_channel(owner, channel)?,
                    CloseMode::Drain => self.mark_close_after_drain(owner, channel)?,
                },
            }
        }
        Ok(count)
    }

    fn mark_close_after_drain(
        &mut self,
        owner: &mut Owner,
        channel: ChannelId,
    ) -> Result<(), SyncChannelError> {
        let Some(route) = self.routes.get_mut(&channel) else {
            owner.handle(channel, OwnerInput::Closed)?;
            return Ok(());
        };
        route.close_after_drain = true;
        Ok(())
    }

    fn close_disconnected_routes(&mut self, owner: &mut Owner) -> Result<(), SyncChannelError> {
        let disconnected = self
            .routes
            .iter()
            .filter_map(|(id, route)| route.commands.is_closed().then_some(*id))
            .collect::<Vec<_>>();
        for id in disconnected {
            self.close_channel(owner, id)?;
        }
        Ok(())
    }

    fn pump_outbound(&mut self, owner: &mut Owner) -> Result<(usize, bool), SyncChannelError> {
        let mut count = self.flush_parked(owner)?;
        if self.has_parked() {
            return Ok((count, false));
        }
        while let Some((channel, output)) = owner.poll_outbound() {
            if !self.route_output(owner, channel, output)? {
                return Ok((count, false));
            }
            count = count.saturating_add(1);
        }
        Ok((count, true))
    }

    fn finish_draining_routes(&mut self, owner: &mut Owner) -> Result<(), SyncChannelError> {
        let draining = self
            .routes
            .iter()
            .filter_map(|(id, route)| {
                (route.close_after_drain && route.parked.is_none()).then_some(*id)
            })
            .collect::<Vec<_>>();
        for id in draining {
            self.close_channel(owner, id)?;
        }
        Ok(())
    }

    fn flush_parked(&mut self, owner: &mut Owner) -> Result<usize, SyncChannelError> {
        let mut sent: usize = 0;
        let mut disconnected = Vec::new();
        let ids = self.routes.keys().copied().collect::<Vec<_>>();
        for id in ids {
            let Some(route) = self.routes.get_mut(&id) else {
                continue;
            };
            let Some(command) = route.parked.take() else {
                continue;
            };
            match route.commands.try_send(command) {
                Ok(()) => sent = sent.saturating_add(1),
                Err(mpsc::error::TrySendError::Full(command)) => {
                    route.parked = Some(command);
                }
                Err(mpsc::error::TrySendError::Closed(_)) => disconnected.push(id),
            }
        }
        for id in disconnected {
            self.close_channel(owner, id)?;
        }
        Ok(sent)
    }

    fn has_parked(&self) -> bool {
        self.routes.values().any(|route| route.parked.is_some())
    }

    fn route_output(
        &mut self,
        owner: &mut Owner,
        channel: ChannelId,
        output: OwnerOutput,
    ) -> Result<bool, SyncChannelError> {
        match output {
            OwnerOutput::Message(message) => {
                self.route_message(owner, channel, encode_message(&message))
            }
            OwnerOutput::Reset => {
                self.send_reset(owner, channel)?;
                Ok(true)
            }
        }
    }

    fn route_message(
        &mut self,
        owner: &mut Owner,
        channel: ChannelId,
        bytes: Vec<u8>,
    ) -> Result<bool, SyncChannelError> {
        let Some(route) = self.routes.get_mut(&channel) else {
            return Err(SyncChannelError::MissingRoute {
                channel: channel.get(),
            });
        };
        match route.commands.try_send(bytes) {
            Ok(()) => Ok(true),
            Err(mpsc::error::TrySendError::Full(bytes)) => {
                route.parked = Some(bytes);
                Ok(false)
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.close_channel(owner, channel)?;
                Ok(true)
            }
        }
    }

    fn send_reset(
        &mut self,
        owner: &mut Owner,
        channel: ChannelId,
    ) -> Result<(), SyncChannelError> {
        let Some(route) = self.routes.get_mut(&channel) else {
            return Err(SyncChannelError::MissingRoute {
                channel: channel.get(),
            });
        };
        let reset = route.reset.take();
        match reset {
            Some(reset) => {
                if reset.send(()).is_ok() {
                    Ok(())
                } else {
                    self.close_channel(owner, channel)
                }
            }
            None => self.close_channel(owner, channel),
        }
    }

    fn close_channel(
        &mut self,
        owner: &mut Owner,
        channel: ChannelId,
    ) -> Result<(), SyncChannelError> {
        owner.handle(channel, OwnerInput::Closed)?;
        self.routes.remove(&channel);
        Ok(())
    }
}
