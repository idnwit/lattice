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

/// Single-owner synchronous binding service for many sync channels.
///
/// The service owns the sans-IO [`Owner`], allocates fresh local channel ids,
/// and routes bounded command queues. It performs no I/O, starts no thread or
/// task, and shares no mutable state. Call [`Self::pump`] from the service's
/// owner thread or task; drive every returned [`OwnerChannel`] explicitly.
pub struct OwnerService {
    owner: Owner,
    next_channel: u64,
    events_tx: mpsc::Sender<OwnerEvent>,
    events_rx: mpsc::Receiver<OwnerEvent>,
    routes: BTreeMap<ChannelId, OwnerRoute>,
}

impl OwnerService {
    /// Creates a service around one owner engine.
    #[must_use]
    pub fn new(owner: Owner) -> Self {
        let (events_tx, events_rx) = mpsc::channel(OWNER_EVENT_QUEUE_LEN);
        Self {
            owner,
            next_channel: 1,
            events_tx,
            events_rx,
            routes: BTreeMap::new(),
        }
    }

    /// Borrows the owned engine for inspection.
    #[must_use]
    pub const fn owner(&self) -> &Owner {
        &self.owner
    }

    /// Mutably borrows the owned engine for registration, removal, and apply.
    ///
    /// Call [`Self::pump`] after mutation so generated outputs are routed.
    /// The service remains the sole owner; do not clone or share this borrow.
    pub fn owner_mut(&mut self) -> &mut Owner {
        &mut self.owner
    }

    /// Number of live local channel routes.
    #[must_use]
    pub fn channel_count(&self) -> usize {
        self.routes.len()
    }

    /// Consumes the service and returns the owned engine.
    ///
    /// Dropping the service halves closes command queues, so already routed
    /// channel output is drained by channel drivers before they finish.
    #[must_use]
    pub fn into_owner(self) -> Owner {
        self.owner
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
        self.owner.open_channel(id);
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
    pub fn pump(&mut self) -> Result<OwnerPump, SyncChannelError> {
        let events = self.pump_inbound()?;
        self.close_disconnected_routes()?;
        let (outputs, exhausted) = self.pump_outbound()?;
        if exhausted {
            self.finish_draining_routes()?;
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

    fn pump_inbound(&mut self) -> Result<usize, SyncChannelError> {
        let mut count: usize = 0;
        loop {
            let event = match self.events_rx.try_recv() {
                Ok(event) => event,
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    return Err(SyncChannelError::ServiceClosed);
                }
            };
            count = count.saturating_add(1);
            match event {
                OwnerEvent::Message { channel, message } => {
                    self.owner.handle(channel, OwnerInput::Message(message))?;
                }
                OwnerEvent::Closed { channel, mode } => match mode {
                    CloseMode::Abort => self.close_channel(channel)?,
                    CloseMode::Drain => self.mark_close_after_drain(channel)?,
                },
            }
        }
        Ok(count)
    }

    fn mark_close_after_drain(&mut self, channel: ChannelId) -> Result<(), SyncChannelError> {
        let Some(route) = self.routes.get_mut(&channel) else {
            self.owner.handle(channel, OwnerInput::Closed)?;
            return Ok(());
        };
        route.close_after_drain = true;
        Ok(())
    }

    fn close_disconnected_routes(&mut self) -> Result<(), SyncChannelError> {
        let disconnected = self
            .routes
            .iter()
            .filter_map(|(id, route)| route.commands.is_closed().then_some(*id))
            .collect::<Vec<_>>();
        for id in disconnected {
            self.close_channel(id)?;
        }
        Ok(())
    }

    fn pump_outbound(&mut self) -> Result<(usize, bool), SyncChannelError> {
        let mut count = self.flush_parked()?;
        if self.has_parked() {
            return Ok((count, false));
        }
        while let Some((channel, output)) = self.owner.poll_outbound() {
            if !self.route_output(channel, output)? {
                return Ok((count, false));
            }
            count = count.saturating_add(1);
        }
        Ok((count, true))
    }

    fn finish_draining_routes(&mut self) -> Result<(), SyncChannelError> {
        let draining = self
            .routes
            .iter()
            .filter_map(|(id, route)| {
                (route.close_after_drain && route.parked.is_none()).then_some(*id)
            })
            .collect::<Vec<_>>();
        for id in draining {
            self.close_channel(id)?;
        }
        Ok(())
    }

    fn flush_parked(&mut self) -> Result<usize, SyncChannelError> {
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
            self.close_channel(id)?;
        }
        Ok(sent)
    }

    fn has_parked(&self) -> bool {
        self.routes.values().any(|route| route.parked.is_some())
    }

    fn route_output(
        &mut self,
        channel: ChannelId,
        output: OwnerOutput,
    ) -> Result<bool, SyncChannelError> {
        match output {
            OwnerOutput::Message(message) => self.route_message(channel, encode_message(&message)),
            OwnerOutput::Reset => {
                self.send_reset(channel)?;
                Ok(true)
            }
        }
    }

    fn route_message(
        &mut self,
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
                self.close_channel(channel)?;
                Ok(true)
            }
        }
    }

    fn send_reset(&mut self, channel: ChannelId) -> Result<(), SyncChannelError> {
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
                    self.close_channel(channel)
                }
            }
            None => self.close_channel(channel),
        }
    }

    fn close_channel(&mut self, channel: ChannelId) -> Result<(), SyncChannelError> {
        self.owner.handle(channel, OwnerInput::Closed)?;
        self.routes.remove(&channel);
        Ok(())
    }
}
