//! `direct` off and on, live (13-path-control.md, rule 37; specs/features/settings.md,
//! `lattice.connectivity.direct`).

use super::origin::Path;
use super::{LinkCore, Slot};
use lattice_key::NodeId;
use std::time::Duration;

/// Whether the link makes and uses direct paths (13-path-control.md, rule 37).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Direct {
    /// Direct paths as usual: direct `INIT`s, candidates and punch rounds.
    #[default]
    On,
    /// Relay paths only: no direct `INIT`, candidate list or punch round, and a raw `INIT`,
    /// `PING` or `PONG` is dropped.
    Off,
}

impl LinkCore {
    /// Turns direct paths on or off, at once (13-path-control.md, rule 37). Off removes
    /// every direct path and every direct handshake not confirmed yet, and a peer whose
    /// current path was direct moves to its relay path and is poked; on announces our
    /// candidates to every connected peer with a relay path, which starts a punch round
    /// (rules 28, 30). Returns whether it changed.
    pub fn set_direct(&mut self, now: Duration, direct: Direct) -> bool {
        if self.direct == direct {
            return false;
        }
        self.direct = direct;
        tracing::info!(?direct, "direct paths set");
        if direct == Direct::Off {
            self.drop_direct_slots();
        }
        let nodes: Vec<NodeId> = self.peers.iter().map(|(n, _)| *n).collect();
        for node in nodes {
            match direct {
                Direct::Off => self.drop_directs(node),
                Direct::On => self.announce(now, node),
            }
        }
        true
    }

    /// Whether direct paths are off (rule 37).
    pub(super) fn direct_off(&self) -> bool {
        self.direct == Direct::Off
    }

    /// Rule 37: our `INIT`s sent direct and the responder sessions answered on a direct path
    /// that have not confirmed yet end, so no direct path appears from them, even for a node
    /// that is no peer yet.
    fn drop_direct_slots(&mut self) {
        self.slots.retain(|_, slot| match slot {
            Slot::Pending(p) => !matches!(p.path, Path::Direct(_)),
            Slot::Session(s) => s.confirmed().is_some() || !matches!(s.path(), Path::Direct(_)),
        });
    }

    /// Rule 37: `node` loses its direct paths and its punch state; a direct current path
    /// moves to its relay path, poked.
    fn drop_directs(&mut self, node: NodeId) {
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        peer.punch.stop();
        peer.moving = None;
        peer.init_on = None;
        let directs: Vec<Path> = peer
            .paths
            .iter()
            .copied()
            .filter(|p| matches!(p, Path::Direct(_)))
            .collect();
        for path in directs {
            self.peers.drop_path(node, path);
        }
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        let moved = peer.current.is_some_and(|c| matches!(c, Path::Direct(_)));
        if moved {
            // The selector's order: the oldest relay path first (rule 21).
            let relay = peer
                .paths
                .iter()
                .rev()
                .find(|p| matches!(p, Path::Relay(_)));
            peer.current = relay.copied();
        }
        self.report(node, moved);
    }
}
