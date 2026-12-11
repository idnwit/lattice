//! The one sanctioned shared atomic of this crate: a coalesced network-change
//! signal. Every other owner-core interaction is a bounded channel command.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Coalesced network-change notification shared by facades and the owner core.
///
/// Facades call [`Self::set`]; the core drains the flag with [`Self::take`]
/// once per pump. A storm of notifications neither fills the bounded command
/// channel nor is lost, because duplicate `LinkInput::NetworkChanged`
/// application is harmless and the flag stays set until drained.
#[derive(Debug, Clone)]
pub(crate) struct NetworkChanged {
    #[expect(
        clippy::disallowed_types,
        reason = "the coalesced network-change signal cannot be lost to a full command channel; drained only by the single owner core"
    )]
    flag: Arc<AtomicBool>,
}

impl NetworkChanged {
    pub(crate) fn new() -> Self {
        #[expect(
            clippy::disallowed_types,
            reason = "the coalesced network-change signal cannot be lost to a full command channel; drained only by the single owner core"
        )]
        let flag = Arc::new(AtomicBool::new(false));
        Self { flag }
    }

    /// Marks the network as changed. Cheap, wait-free and idempotent.
    pub(crate) fn set(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Drains one pending notification, returning whether one was set.
    pub(crate) fn take(&self) -> bool {
        self.flag.swap(false, Ordering::AcqRel)
    }
}
