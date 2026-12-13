use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{ChannelReader, ChannelWriter, RpcConn, RpcError, SYNC_CHANNEL_ID};
use lattice_sync_replica::Replica;
use tokio::sync::mpsc;

use crate::error::SyncChannelError;
use crate::replica_link::{
    REPLICA_COMMAND_QUEUE_LEN, REPLICA_FRAME_QUEUE_LEN, ReplicaCommand, ReplicaLink,
};

/// How one replica-side channel serving ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServeEnd {
    /// The owner finished its send direction; the replica finished cleanly too.
    PeerFinished,
    /// The replica reset the channel after an incompatible peer message.
    Reset,
    /// Resync attempts were exhausted; the send side was finished cleanly.
    Failed,
}

/// Opens one fresh sync channel and serves it for `replica` until it ends.
///
/// The function performs no reconnect and starts no task: reconnect policy and
/// execution belong to the host. The persistent replica engine is borrowed, so
/// one caller owns it for the whole channel lifetime. Every outbound message
/// is encoded with the strict canonical sync codec and written as one RPC
/// frame; inbound raw frames are fed unchanged to the replica engine. Hosts
/// that keep the replica elsewhere use [`open_replica_channel`] instead.
pub async fn serve_replica<C>(
    conn: &RpcConn<C>,
    replica: &mut Replica,
) -> Result<ServeEnd, SyncChannelError>
where
    C: ReliableConn,
{
    if replica.is_failed() {
        return Ok(ServeEnd::Failed);
    }
    let (driver, mut link) = open_replica_channel(conn).await?;
    let relay = async {
        loop {
            link.pump(replica);
            if link.is_closed() {
                return;
            }
            link.ready().await;
        }
    };
    let (end, ()) = tokio::join!(driver.serve(), relay);
    end
}

/// Opens one fresh sync channel for a replica the caller owns.
///
/// Returns the explicit async driver and the synchronous [`ReplicaLink`] the
/// replica owner pumps. Nothing is fed to any replica yet: the link's first
/// input is `ChannelOpened`. The caller drives the returned
/// [`ReplicaChannel`] on a thread or executor of its choice.
pub async fn open_replica_channel<C>(
    conn: &RpcConn<C>,
) -> Result<(ReplicaChannel<C::Send, C::Recv>, ReplicaLink), SyncChannelError>
where
    C: ReliableConn,
{
    let channel = conn.open_channel(SYNC_CHANNEL_ID).await?;
    let (writer, reader) = channel.split();
    let (frames_tx, frames_rx) = mpsc::channel(REPLICA_FRAME_QUEUE_LEN);
    let (commands_tx, commands_rx) = mpsc::channel(REPLICA_COMMAND_QUEUE_LEN);
    let driver = ReplicaChannel {
        writer,
        reader,
        frames: frames_tx,
        commands: commands_rx,
        pending: None,
    };
    Ok((driver, ReplicaLink::new(frames_rx, commands_tx)))
}

enum Step {
    Command(Option<ReplicaCommand>),
    /// A pending frame was handed to the link; `false` means the link is gone.
    Forwarded(bool),
    Frame(Result<Option<bytes::Bytes>, RpcError>),
}

/// Explicit async driver of one replica-side sync channel.
///
/// This is not a task and owns no hidden thread. It talks to its
/// [`ReplicaLink`] only through bounded queues and always keeps serving
/// commands while a frame waits for queue space.
pub struct ReplicaChannel<S, R> {
    writer: ChannelWriter<S>,
    reader: ChannelReader<R>,
    frames: mpsc::Sender<Vec<u8>>,
    commands: mpsc::Receiver<ReplicaCommand>,
    pending: Option<Vec<u8>>,
}

impl<S, R> ReplicaChannel<S, R>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    /// Serves the channel until peer EOF, a terminal replica output,
    /// transport failure, or link drop.
    ///
    /// Commands are written in emission order and preferred over reads. A
    /// dropped link finishes the send direction and reports `ServiceClosed`.
    pub async fn serve(mut self) -> Result<ServeEnd, SyncChannelError> {
        loop {
            let step = tokio::select! {
                biased;
                command = self.commands.recv() => Step::Command(command),
                permit = self.frames.reserve(), if self.pending.is_some() => {
                    Step::Forwarded(match (permit, self.pending.take()) {
                        (Ok(permit), Some(frame)) => {
                            permit.send(frame);
                            true
                        }
                        (Ok(_), None) => true,
                        (Err(_), _) => false,
                    })
                }
                frame = self.reader.read_message(), if self.pending.is_none() => Step::Frame(frame),
            };
            if let Some(end) = self.handle(step).await? {
                return Ok(end);
            }
        }
    }

    async fn handle(&mut self, step: Step) -> Result<Option<ServeEnd>, SyncChannelError> {
        match step {
            Step::Command(Some(command)) => self.handle_command(command).await,
            Step::Command(None) | Step::Forwarded(false) => {
                self.writer.finish()?;
                Err(SyncChannelError::ServiceClosed)
            }
            Step::Forwarded(true) => Ok(None),
            Step::Frame(Ok(Some(frame))) => {
                self.pending = Some(frame.to_vec());
                Ok(None)
            }
            Step::Frame(Ok(None)) => {
                self.writer.finish()?;
                Ok(Some(ServeEnd::PeerFinished))
            }
            Step::Frame(Err(error)) => Err(error.into()),
        }
    }

    async fn handle_command(
        &mut self,
        command: ReplicaCommand,
    ) -> Result<Option<ServeEnd>, SyncChannelError> {
        match command {
            ReplicaCommand::Send(bytes) => {
                self.writer.write_message(&bytes).await?;
                Ok(None)
            }
            ReplicaCommand::Reset => {
                self.writer.reset()?;
                Ok(Some(ServeEnd::Reset))
            }
            ReplicaCommand::Finish => {
                self.writer.finish()?;
                Ok(Some(ServeEnd::Failed))
            }
        }
    }
}
