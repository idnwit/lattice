use lattice_sync_replica::{RESYNC_MAX_ATTEMPTS, Replica, ReplicaInput, ReplicaOutput};
use lattice_sync_wire::encode_message;
use tokio::sync::mpsc;

use crate::owner_router::OWNER_COMMAND_QUEUE_LEN;

/// Bounded FIFO of raw inbound frames from a replica channel driver.
///
/// One full owner catchup burst fits; more input backpressures the driver's
/// transport reads rather than queueing without limit.
pub const REPLICA_FRAME_QUEUE_LEN: usize = OWNER_COMMAND_QUEUE_LEN;

/// Bounded FIFO of replica commands toward its channel driver.
///
/// The capacity is one `hello`, the bounded consecutive `resync` burst, and
/// one terminal reset or finish. Overflow never drops output: the link parks
/// one command and stops consuming input until it is accepted.
pub const REPLICA_COMMAND_QUEUE_LEN: usize = RESYNC_MAX_ATTEMPTS as usize + 2;

/// One replica action for the channel driver, in emission order.
#[derive(Debug)]
pub(crate) enum ReplicaCommand {
    /// Write this already encoded sync message as one frame.
    Send(Vec<u8>),
    /// Reset the send direction (`ReplicaOutput::Reset`).
    Reset,
    /// Finish the send direction (`ReplicaOutput::Failed`).
    Finish,
    /// Every frame before the driver's end of input was handled and its
    /// outputs routed ahead of this command; the driver may now act on EOF
    /// or its read error.
    EndAcked,
}

/// One inbound item from the driver, in transport order.
#[derive(Debug)]
pub(crate) enum Inbound {
    /// One raw frame.
    Frame(Vec<u8>),
    /// Reading ended (EOF or a read error kept by the driver).
    End,
}

/// Work performed by one synchronous replica-link pump.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplicaPump {
    /// Inputs handed to the replica, including open and close.
    pub inputs: usize,
    /// Replica outputs routed to the channel driver.
    pub outputs: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// `ChannelOpened` not yet delivered.
    Opening,
    /// Frames flow both ways.
    Open,
    /// A terminal output was routed; only `ChannelClosed` remains.
    Ending,
    /// `ChannelClosed` was delivered; the link is done.
    Closed,
}

/// Synchronous replica-side end of one sync channel.
///
/// The caller owns the replica (a bare [`Replica`] or any owner that embeds
/// one) and pumps it through this link from its owner thread or task. The
/// link carries raw frames in and encoded outputs out over bounded queues to
/// its [`crate::ReplicaChannel`] driver; it performs no I/O and shares no
/// mutable state. Input order is exactly the old `serve_replica` order:
/// `ChannelOpened`, frames in transport order with each frame's outputs routed
/// before the next frame, then `ChannelClosed` once.
#[derive(Debug)]
pub struct ReplicaLink {
    frames: mpsc::Receiver<Inbound>,
    commands: mpsc::Sender<ReplicaCommand>,
    parked: Option<ReplicaCommand>,
    peeked: Option<Option<Inbound>>,
    stage: Stage,
}

impl ReplicaLink {
    pub(crate) const fn new(
        frames: mpsc::Receiver<Inbound>,
        commands: mpsc::Sender<ReplicaCommand>,
    ) -> Self {
        Self {
            frames,
            commands,
            parked: None,
            peeked: None,
            stage: Stage::Opening,
        }
    }

    /// Whether `ChannelClosed` has been delivered; later pumps do nothing.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.stage == Stage::Closed
    }

    /// Pumps a bare [`Replica`]; see [`Self::pump_with`].
    pub fn pump(&mut self, replica: &mut Replica) -> ReplicaPump {
        self.pump_with(replica, Replica::handle, Replica::poll_output)
    }

    /// Feeds available inputs to `target` and routes its outputs.
    ///
    /// `handle` and `poll` reach the replica inside `target`, for example
    /// `Replica::handle` and `Replica::poll_output`. Synchronous and
    /// nonblocking; scheduling and wakeups belong to the host. After a
    /// terminal `Reset` or `Failed` output the link stops polling outputs and
    /// delivers `ChannelClosed` next. Outputs are never polled after close, so
    /// terminal outputs stay observable to the host.
    pub fn pump_with<T>(
        &mut self,
        target: &mut T,
        mut handle: impl FnMut(&mut T, ReplicaInput),
        mut poll: impl FnMut(&mut T) -> Option<ReplicaOutput>,
    ) -> ReplicaPump {
        let mut pump = ReplicaPump::default();
        while self.stage != Stage::Closed && self.route_outputs(target, &mut poll, &mut pump) {
            let Some(input) = self.next_input() else {
                break;
            };
            if input == ReplicaInput::ChannelClosed {
                self.stage = Stage::Closed;
            }
            handle(target, input);
            pump.inputs = pump.inputs.saturating_add(1);
        }
        pump
    }

    /// Waits until [`Self::pump`] can make progress, so hosts need not poll.
    ///
    /// Resolves when a parked command found queue space (it is handed over
    /// here) or an input is available; at once when the link is closed or a
    /// pump is already due. Cancel-safe: use it as one arm of the host's
    /// `select!`, then pump.
    pub async fn ready(&mut self) {
        if self.stage == Stage::Closed {
            return;
        }
        if self.parked.is_some() {
            // A reserve error means the driver ended; its dropped frame queue
            // then yields `ChannelClosed` at a later pump.
            if let Ok(permit) = self.commands.reserve().await
                && let Some(command) = self.parked.take()
            {
                permit.send(command);
            }
            return;
        }
        if self.stage == Stage::Open && self.peeked.is_none() {
            self.peeked = Some(self.frames.recv().await);
        }
    }

    /// Routes pending outputs; `false` while a parked command still waits.
    fn route_outputs<T>(
        &mut self,
        target: &mut T,
        poll: &mut impl FnMut(&mut T) -> Option<ReplicaOutput>,
        pump: &mut ReplicaPump,
    ) -> bool {
        if let Some(command) = self.parked.take()
            && !self.try_route(command)
        {
            return false;
        }
        while self.stage == Stage::Open {
            let Some(output) = poll(target) else {
                break;
            };
            pump.outputs = pump.outputs.saturating_add(1);
            let command = match output {
                ReplicaOutput::Send(message) => ReplicaCommand::Send(encode_message(&message)),
                ReplicaOutput::Reset => ReplicaCommand::Reset,
                ReplicaOutput::Failed => ReplicaCommand::Finish,
            };
            if !matches!(command, ReplicaCommand::Send(_)) {
                self.stage = Stage::Ending;
            }
            if !self.try_route(command) {
                return false;
            }
        }
        true
    }

    /// Queues one command; parks it and returns `false` when the queue is
    /// full. A closed queue drops it: the driver already ended.
    fn try_route(&mut self, command: ReplicaCommand) -> bool {
        match self.commands.try_send(command) {
            Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => true,
            Err(mpsc::error::TrySendError::Full(command)) => {
                self.parked = Some(command);
                false
            }
        }
    }

    fn next_input(&mut self) -> Option<ReplicaInput> {
        match self.stage {
            Stage::Opening => {
                self.stage = Stage::Open;
                Some(ReplicaInput::ChannelOpened)
            }
            Stage::Ending => Some(ReplicaInput::ChannelClosed),
            Stage::Closed => None,
            Stage::Open => {
                let inbound = match self.peeked.take() {
                    Some(inbound) => inbound,
                    None => match self.frames.try_recv() {
                        Ok(inbound) => Some(inbound),
                        Err(mpsc::error::TryRecvError::Empty) => return None,
                        Err(mpsc::error::TryRecvError::Disconnected) => None,
                    },
                };
                match inbound {
                    Some(Inbound::Frame(frame)) => Some(ReplicaInput::Frame(frame)),
                    Some(Inbound::End) => self.acknowledge_end(),
                    None => Some(ReplicaInput::ChannelClosed),
                }
            }
        }
    }

    /// Routes the end acknowledgement behind every earlier output; the close
    /// is delivered once it is queued.
    fn acknowledge_end(&mut self) -> Option<ReplicaInput> {
        self.stage = Stage::Ending;
        if self.try_route(ReplicaCommand::EndAcked) {
            Some(ReplicaInput::ChannelClosed)
        } else {
            None
        }
    }
}
