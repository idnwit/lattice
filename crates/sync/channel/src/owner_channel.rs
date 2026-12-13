use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{ChannelReader, ChannelWriter, RpcError};
use lattice_sync_owner::ChannelId;
use lattice_sync_wire::{SyncMessage, decode_message};
use tokio::sync::{mpsc, oneshot};

use crate::error::SyncChannelError;

pub(crate) enum OwnerEvent {
    Message {
        channel: ChannelId,
        message: SyncMessage,
    },
    Closed {
        channel: ChannelId,
        mode: CloseMode,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseMode {
    Drain,
    Abort,
}

enum Flow {
    Continue,
    Done,
}

enum Step {
    ResetSignal(Result<(), oneshot::error::RecvError>),
    Command(Option<Vec<u8>>),
    Frame(Result<Option<bytes::Bytes>, RpcError>),
}

/// Explicit async driver of one accepted owner-side sync channel.
///
/// This is not a task and owns no hidden thread. The caller chooses where to
/// drive or spawn it. It communicates with its [`crate::OwnerRouter`] (directly
/// or inside [`crate::OwnerService`]) only through the bounded queues created
/// by [`crate::OwnerRouter::accept_channel`].
pub struct OwnerChannel<S, R> {
    channel: ChannelId,
    writer: ChannelWriter<S>,
    reader: ChannelReader<R>,
    events: mpsc::Sender<OwnerEvent>,
    commands: mpsc::Receiver<Vec<u8>>,
    reset: oneshot::Receiver<()>,
    commands_open: bool,
    reset_open: bool,
    reading: bool,
    close_notified: bool,
}

impl<S, R> OwnerChannel<S, R>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    pub(crate) fn new(
        channel: ChannelId,
        writer: ChannelWriter<S>,
        reader: ChannelReader<R>,
        events: mpsc::Sender<OwnerEvent>,
        commands: mpsc::Receiver<Vec<u8>>,
        reset: oneshot::Receiver<()>,
    ) -> Self {
        Self {
            channel,
            writer,
            reader,
            events,
            commands,
            reset,
            commands_open: true,
            reset_open: true,
            reading: true,
            close_notified: false,
        }
    }

    /// Local service channel id allocated by the owner service.
    #[must_use]
    pub const fn channel_id(&self) -> ChannelId {
        self.channel
    }

    /// Serves the channel until reset, transport close, or service shutdown.
    ///
    /// Canonical decoding happens at this boundary. Malformed or noncanonical
    /// input resets immediately and is reported to the owner as a close. After
    /// peer EOF, already routed outbound commands are drained before finish.
    /// A reset control signal preempts queued output and never finishes cleanly.
    pub async fn serve(mut self) -> Result<(), SyncChannelError> {
        let outcome = self.run().await;
        let notify = self.notify_closed(CloseMode::Abort).await;
        match (outcome, notify) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), _) => Err(error),
            (Ok(()), Err(error)) => Err(error),
        }
    }

    async fn run(&mut self) -> Result<(), SyncChannelError> {
        loop {
            let step = tokio::select! {
                biased;
                signal = &mut self.reset, if self.reset_open => Step::ResetSignal(signal),
                command = self.commands.recv(), if self.commands_open => Step::Command(command),
                frame = self.reader.read_message(), if self.reading => Step::Frame(frame),
            };
            match self.handle_step(step).await {
                Ok(Flow::Continue) => {}
                Ok(Flow::Done) => return Ok(()),
                Err(error) => {
                    match self.notify_closed(CloseMode::Abort).await {
                        // Preserve the transport error. If notification also
                        // fails, the service is already gone and cannot be told.
                        Ok(()) | Err(_) => {}
                    }
                    return Err(error);
                }
            }
        }
    }

    async fn handle_step(&mut self, step: Step) -> Result<Flow, SyncChannelError> {
        match step {
            Step::ResetSignal(signal) => self.handle_reset_signal(signal),
            Step::Command(command) => self.handle_command(command).await,
            Step::Frame(frame) => self.handle_frame(frame).await,
        }
    }

    fn handle_reset_signal(
        &mut self,
        signal: Result<(), oneshot::error::RecvError>,
    ) -> Result<Flow, SyncChannelError> {
        match signal {
            Ok(()) => {
                self.writer.reset()?;
                Ok(Flow::Done)
            }
            Err(_) => {
                self.reset_open = false;
                Ok(Flow::Continue)
            }
        }
    }

    async fn handle_command(&mut self, command: Option<Vec<u8>>) -> Result<Flow, SyncChannelError> {
        match command {
            Some(bytes) => {
                self.writer.write_message(&bytes).await?;
                Ok(Flow::Continue)
            }
            None => {
                self.commands_open = false;
                self.writer.finish()?;
                Ok(if self.reading {
                    Flow::Continue
                } else {
                    Flow::Done
                })
            }
        }
    }

    async fn handle_frame(
        &mut self,
        frame: Result<Option<bytes::Bytes>, RpcError>,
    ) -> Result<Flow, SyncChannelError> {
        match frame {
            Err(error) => Err(error.into()),
            Ok(None) => {
                self.notify_closed(CloseMode::Drain).await?;
                self.reading = false;
                Ok(if self.commands_open {
                    Flow::Continue
                } else {
                    Flow::Done
                })
            }
            Ok(Some(bytes)) => self.handle_payload(&bytes).await,
        }
    }

    async fn handle_payload(&mut self, bytes: &[u8]) -> Result<Flow, SyncChannelError> {
        let message = match decode_message(bytes) {
            Ok(message) => message,
            Err(_) => {
                self.writer.reset()?;
                self.notify_closed(CloseMode::Abort).await?;
                return Ok(Flow::Done);
            }
        };
        self.events
            .send(OwnerEvent::Message {
                channel: self.channel,
                message,
            })
            .await
            .map_err(|_| SyncChannelError::ServiceClosed)?;
        Ok(Flow::Continue)
    }

    async fn notify_closed(&mut self, mode: CloseMode) -> Result<(), SyncChannelError> {
        if self.close_notified {
            return Ok(());
        }
        self.events
            .send(OwnerEvent::Closed {
                channel: self.channel,
                mode,
            })
            .await
            .map_err(|_| SyncChannelError::ServiceClosed)?;
        self.close_notified = true;
        Ok(())
    }
}
