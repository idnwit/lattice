use lattice_sync_state::{Node, Registry};
use lattice_sync_wire::SyncMessage;

use crate::JournalStore;

/// Opaque identifier of one RPC channel driving the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelId(u64);

impl ChannelId {
    /// Wraps a transport-owned channel number.
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The wrapped transport-owned channel number.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Registration data of one owned stream.
///
/// `incarnation` must be nonzero. `initial` is validated against `registry`
/// at registration. `journal` is the synchronous storage boundary of SP-88;
/// use [`crate::MemoryJournal`] for the memory-only R3 implementation.
pub struct StreamSpec {
    /// Stream name conforming to SP-83 through SP-85.
    pub name: String,
    /// Nonzero incarnation of this continuous ownership lifetime.
    pub incarnation: u64,
    /// Schema version of the stream family.
    pub schema_version: u32,
    /// Initial authoritative state; tip starts at 0.
    pub initial: Node,
    /// Object schemas and domain types of the stream family.
    pub registry: Registry,
    /// Journal storage for this stream.
    pub journal: Box<dyn JournalStore>,
}

impl StreamSpec {
    /// Convenience constructor using memory-only journal storage.
    pub fn memory(
        name: impl Into<String>,
        incarnation: u64,
        schema_version: u32,
        initial: Node,
        registry: Registry,
    ) -> Self {
        Self {
            name: name.into(),
            incarnation,
            schema_version,
            initial,
            registry,
            journal: Box::new(crate::MemoryJournal::new()),
        }
    }
}

/// Input event from one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerInput {
    /// One decoded channel message.
    Message(SyncMessage),
    /// The transport closed the channel.
    Closed,
}

/// Output action for one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerOutput {
    /// Send this message on the channel.
    Message(SyncMessage),
    /// Reset and close the channel.
    Reset,
}
