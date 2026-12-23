//! Starting the pairing service of one running node.

use super::NodeHandle;
use crate::control::{ControlError, DataDirLock};
use crate::pairing::{PairingHandle, PairingService, ServiceParts};
use crate::pending::{PAIR_CONNECT_TTL, PAIR_INVITE_TTL};
use std::path::Path;
use std::time::Duration;

impl NodeHandle {
    /// Starts restart-free pairing: the control socket in `data_dir`, and the
    /// pins added to the running node, which reach `config.toml` only once
    /// their peer connected. `lock` is held until shutdown. A second call
    /// returns the running service's handle.
    ///
    /// # Errors
    ///
    /// The socket cannot be served.
    pub fn start_pairing(
        &mut self,
        data_dir: &Path,
        lock: DataDirLock,
    ) -> Result<PairingHandle, ControlError> {
        self.pairing_service(data_dir, lock, (PAIR_CONNECT_TTL, PAIR_INVITE_TTL))
    }

    /// [`Self::start_pairing`] with `ttl` for both the connection attempt and
    /// the invite, for tests.
    ///
    /// # Errors
    ///
    /// The same as [`Self::start_pairing`].
    #[cfg(feature = "testkit")]
    pub fn start_pairing_with_ttl(
        &mut self,
        data_dir: &Path,
        lock: DataDirLock,
        ttl: Duration,
    ) -> Result<PairingHandle, ControlError> {
        self.pairing_service(data_dir, lock, (ttl, ttl))
    }

    fn pairing_service(
        &mut self,
        data_dir: &Path,
        lock: DataDirLock,
        (connect_ttl, invite_ttl): (Duration, Duration),
    ) -> Result<PairingHandle, ControlError> {
        if let Some(inbox) = self.pairing_inbox.take() {
            self.pairing = Some(PairingService::start(ServiceParts {
                data_dir,
                connect_ttl,
                invite_ttl,
                lock,
                live_pins: self.live_pins.clone(),
                notice: self.notice.clone(),
                inbox,
            })?);
        }
        self.pairing
            .as_ref()
            .map(PairingService::handle)
            .ok_or(ControlError::InUse)
    }
}
