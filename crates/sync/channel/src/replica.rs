use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{ChannelReader, ChannelWriter, RpcConn, RpcError, SYNC_CHANNEL_ID};
use lattice_sync_replica::{Replica, ReplicaInput, ReplicaOutput};
use lattice_sync_wire::encode_message;

use crate::error::SyncChannelError;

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
/// frame; inbound raw frames are fed unchanged to the replica engine.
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
    let channel = conn.open_channel(SYNC_CHANNEL_ID).await?;
    let (mut writer, mut reader) = channel.split();
    replica.handle(ReplicaInput::ChannelOpened);
    let outcome = serve_open_channel(replica, &mut writer, &mut reader).await;
    replica.handle(ReplicaInput::ChannelClosed);
    outcome
}

async fn serve_open_channel<S, R>(
    replica: &mut Replica,
    writer: &mut ChannelWriter<S>,
    reader: &mut ChannelReader<R>,
) -> Result<ServeEnd, SyncChannelError>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    if let Some(end) = drain_replica(replica, writer).await? {
        return Ok(end);
    }
    loop {
        match reader.read_message().await {
            Ok(Some(frame)) => {
                replica.handle(ReplicaInput::Frame(frame.to_vec()));
                if let Some(end) = drain_replica(replica, writer).await? {
                    return Ok(end);
                }
            }
            Ok(None) => {
                writer.finish()?;
                return Ok(ServeEnd::PeerFinished);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

async fn drain_replica<S>(
    replica: &mut Replica,
    writer: &mut ChannelWriter<S>,
) -> Result<Option<ServeEnd>, SyncChannelError>
where
    S: ReliableSendStream,
{
    while let Some(output) = replica.poll_output() {
        match output {
            ReplicaOutput::Send(message) => {
                write_sync_message(writer, &message).await?;
            }
            ReplicaOutput::Reset => {
                writer.reset()?;
                return Ok(Some(ServeEnd::Reset));
            }
            ReplicaOutput::Failed => {
                writer.finish()?;
                return Ok(Some(ServeEnd::Failed));
            }
        }
    }
    Ok(None)
}

async fn write_sync_message<S>(
    writer: &mut ChannelWriter<S>,
    message: &lattice_sync_wire::SyncMessage,
) -> Result<(), RpcError>
where
    S: ReliableSendStream,
{
    let bytes = encode_message(message);
    writer.write_message(&bytes).await
}
