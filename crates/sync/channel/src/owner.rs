use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::Channel;
use lattice_sync_owner::Owner;

use crate::error::SyncChannelError;
use crate::owner_channel::OwnerChannel;
use crate::owner_router::{OwnerPump, OwnerRouter};

/// Single-owner synchronous binding service for many sync channels.
///
/// The service owns the sans-IO [`Owner`] together with its
/// [`OwnerRouter`]. It performs no I/O, starts no thread or task, and shares
/// no mutable state. Call [`Self::pump`] from the service's owner thread or
/// task; drive every returned [`OwnerChannel`] explicitly. Hosts that must
/// own the engine themselves use [`OwnerRouter`] directly.
pub struct OwnerService {
    owner: Owner,
    router: OwnerRouter,
}

impl OwnerService {
    /// Creates a service around one owner engine.
    #[must_use]
    pub fn new(owner: Owner) -> Self {
        Self {
            owner,
            router: OwnerRouter::new(),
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
        self.router.channel_count()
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
    /// See [`OwnerRouter::accept_channel`].
    pub fn accept_channel<S, R>(
        &mut self,
        channel: Channel<S, R>,
    ) -> Result<OwnerChannel<S, R>, SyncChannelError>
    where
        S: ReliableSendStream,
        R: ReliableRecvStream,
    {
        self.router.accept_channel(&mut self.owner, channel)
    }

    /// Waits until [`Self::pump`] can make progress.
    ///
    /// See [`OwnerRouter::ready`].
    pub async fn ready(&mut self) {
        self.router.ready().await;
    }

    /// Drains queued inbound events, then routes owner outputs in engine order.
    ///
    /// See [`OwnerRouter::pump`].
    pub fn pump(&mut self) -> Result<OwnerPump, SyncChannelError> {
        self.router.pump(&mut self.owner)
    }
}
