use lattice_sync_state::Registry;
use lattice_sync_wire::SyncMessage;

/// Configuration of one persistent stream subscription.
///
/// `stream` must conform to SP-83 through SP-85; [`crate::Replica`]
/// constructors validate it. `registry` carries the object schemas and
/// domain types of the stream family and validates every confirmed tree.
pub struct ReplicaConfig {
    /// Stream name the subscription serves.
    pub stream: String,
    /// Schema version echoed in every `hello`.
    pub schema_version: u32,
    /// Object schemas and domain types of the stream family.
    pub registry: Registry,
}

/// Durable resume position of a subscription (SP-72).
///
/// `incarnation` is `0` when no incarnation is confirmed (SP-98); the
/// watermark is meaningless then and stays `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResumePoint {
    /// Retained stream incarnation, `0` when none is confirmed.
    pub incarnation: u64,
    /// Highest contiguous applied seq in `incarnation`.
    pub watermark: u64,
}

/// Replica phase of `docs/specs/core/04-sync-resume.md`.
///
/// `Idle` is the no-channel state: before the first channel, after a close,
/// after a reset, and after stream failure. Confirmed state, incarnation,
/// and watermark are retained in `Idle` and drive the next `hello`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No channel is open.
    Idle,
    /// `hello` sent; a snapshot or contiguous deltas are acceptable.
    AwaitingSnapshot,
    /// Watermark advances contiguously; snapshots remain acceptable (SP-35).
    Live,
    /// `resync` sent; all deltas are ignored until the fresh snapshot (SP-65).
    ResyncPending,
}

/// Input event of the subscription.
///
/// The host opens channels, feeds raw framed bytes in transport order, and
/// reports closes. Channels are never reused (SP-60): every reconnect is a
/// fresh [`ReplicaInput::ChannelOpened`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplicaInput {
    /// A fresh channel to the owner opened; the replica sends `hello`.
    ///
    /// A fresh channel requires a preceding [`ReplicaInput::ChannelClosed`]:
    /// while a channel is already open this input is a deterministic no-op
    /// and never emits a second `hello`. After terminal failure (SP-115) it
    /// is ignored entirely.
    ChannelOpened,
    /// One raw frame as delivered by the transport, still encoded.
    Frame(Vec<u8>),
    /// The transport closed or reset the channel.
    ///
    /// Pending `Send` outputs belong to the dead channel and are dropped;
    /// terminal [`ReplicaOutput::Reset`] and [`ReplicaOutput::Failed`]
    /// outputs are host instructions and stay observable.
    ChannelClosed,
}

/// Output action for the host to perform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplicaOutput {
    /// Encode and send this message on the open channel.
    Send(SyncMessage),
    /// Reset the channel: the peer is incompatible and resync cannot help.
    Reset,
    /// Resync attempts are exhausted (SP-67): close the channel and fail the
    /// stream for the replica. The failure is terminal for this subscription
    /// (SP-115): the engine ignores further channel opens, and recovery is
    /// creating a fresh subscription, never reopening the failed one.
    /// Confirmed state and the resume point stay available for presentation
    /// and for seeding the fresh subscription.
    Failed,
}
