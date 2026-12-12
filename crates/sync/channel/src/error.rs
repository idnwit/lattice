use lattice_rpc::RpcError;
use lattice_sync_owner::OwnerError;

/// Sync-over-RPC binding failures.
///
/// Peer protocol violations are normally handled as channel resets and do not
/// become local errors. This type is for local lifecycle, routing, transport,
/// and owner-engine failures.
#[derive(Debug, thiserror::Error)]
pub enum SyncChannelError {
    /// RPC framing or the reliable transport failed.
    #[error(transparent)]
    Rpc(#[from] RpcError),
    /// The owner engine rejected a local operation or could not emit a snapshot.
    #[error(transparent)]
    Owner(#[from] OwnerError),
    /// A channel other than registry id zero was offered to the sync binding.
    #[error("RPC channel id {channel_id} is not the sync channel")]
    WrongChannelId {
        /// The offending RPC registry id.
        channel_id: u32,
    },
    /// The monotonic local channel-id space is exhausted.
    #[error("sync owner channel-id space exhausted")]
    ChannelIdExhausted,
    /// The owner service was dropped while a channel was still being served.
    #[error("sync owner service closed")]
    ServiceClosed,
    /// The owner produced output for a channel with no live route.
    #[error("sync owner output has no live route for channel {channel}")]
    MissingRoute {
        /// Local owner channel id.
        channel: u64,
    },
}

impl SyncChannelError {
    /// Stable machine-readable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Rpc(error) => error.code(),
            Self::Owner(error) => error.code(),
            Self::WrongChannelId { .. } => "sync_channel.wrong_channel_id",
            Self::ChannelIdExhausted => "sync_channel.channel_id_exhausted",
            Self::ServiceClosed => "sync_channel.service_closed",
            Self::MissingRoute { .. } => "sync_channel.missing_route",
        }
    }
}
