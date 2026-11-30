//! Who may connect (03-identity-security.md, Access control rule 1; specs/01-pairing.md,
//! rules 12–13 and 15).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use lattice_key::NodeId;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::allowlist::Allowlist;

/// How often the allowlist file is reread for edits (specs/01-pairing.md, rule 15: a
/// revocation applies within 2 s; proposed). Polling also sees editors that save by rename.
pub const ALLOWLIST_POLL: Duration = Duration::from_secs(1);

/// An unknown NodeId rereads the file at most this often (specs/01-pairing.md, rule 13;
/// proposed).
pub const UNKNOWN_REREAD: Duration = Duration::from_secs(1);

/// Which NodeIds may connect.
///
/// L1 stand-in for the signed device list. Replaced by `lattice-identity` in M2.6.
#[derive(Debug, Clone)]
pub struct PeerPolicy {
    mode: Mode,
}

#[derive(Debug, Clone)]
enum Mode {
    /// Only these nodes.
    List(BTreeSet<NodeId>),
    /// The decks in the allowlist file, cached and followed.
    File(Arc<Watched>),
}

/// The cache of `worker/decks`. The file stays the source of truth.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
)]
#[derive(Debug)]
struct Watched {
    path: PathBuf,
    current: watch::Sender<Allowlist>,
    /// When an unknown NodeId last made us reread the file.
    last_reread: Mutex<Option<Instant>>,
}

impl PeerPolicy {
    /// Allows exactly these nodes.
    pub fn allow_list(nodes: Vec<NodeId>) -> Self {
        Self {
            mode: Mode::List(nodes.into_iter().collect()),
        }
    }

    /// Allows the decks listed in the allowlist file at `path` (`worker/decks`). A missing
    /// file allows no one. Reads the file once now; [`PeerPolicy::follow`] keeps it current.
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
    )]
    pub fn allow_file(path: PathBuf) -> Self {
        let list = read_sync(&path).unwrap_or_default();
        let (current, _) = watch::channel(list);
        Self {
            mode: Mode::File(Arc::new(Watched {
                path,
                current,
                last_reread: Mutex::new(None),
            })),
        }
    }

    /// True when `peer` may connect. An unknown peer rereads the file first, at most once
    /// per [`UNKNOWN_REREAD`], so a line added by hand applies without a restart.
    pub async fn permits(&self, peer: &NodeId) -> bool {
        match &self.mode {
            Mode::List(allowed) => allowed.contains(peer),
            Mode::File(w) => {
                if w.current.borrow().contains(peer) {
                    return true;
                }
                if !w.may_reread(Instant::now()) {
                    return false;
                }
                w.reread().await;
                w.current.borrow().contains(peer)
            }
        }
    }

    /// Resolves once `peer` is no longer allowed: its open connections must close
    /// (rule 13). Never resolves for a fixed list.
    pub async fn revoked(&self, peer: NodeId) {
        let Mode::File(w) = &self.mode else {
            return std::future::pending().await;
        };
        let mut rx = w.current.subscribe();
        loop {
            if !rx.borrow_and_update().contains(&peer) {
                return;
            }
            if rx.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }

    /// Rereads the allowlist file every [`ALLOWLIST_POLL`], forever. Never resolves; a
    /// fixed list has nothing to follow.
    pub async fn follow(&self) {
        let Mode::File(w) = &self.mode else {
            return std::future::pending().await;
        };
        loop {
            tokio::time::sleep(ALLOWLIST_POLL).await;
            w.reread().await;
        }
    }
}

impl Watched {
    /// Claims the reread slot of an unknown NodeId when the last one is old enough.
    fn may_reread(&self, now: Instant) -> bool {
        let mut last = self
            .last_reread
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|t| now.saturating_duration_since(t) < UNKNOWN_REREAD) {
            return false;
        }
        *last = Some(now);
        true
    }

    /// Reloads the file; an unreadable file keeps the cache (logged).
    async fn reread(&self) {
        let list = match tokio::fs::read_to_string(&self.path).await {
            Ok(text) => Allowlist::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Allowlist::default(),
            Err(e) => {
                tracing::warn!(error = %e, "allowlist unreadable; keeping the cached one");
                return;
            }
        };
        self.current.send_if_modified(|cur| {
            if *cur == list {
                return false;
            }
            let gone = cur.decks().filter(|d| !list.contains(d)).count();
            tracing::info!(gone, "allowlist changed");
            *cur = list;
            true
        });
    }
}

/// The file at `path`, `None` when it cannot be read (missing included).
fn read_sync(path: &std::path::Path) -> Option<Allowlist> {
    std::fs::read_to_string(path)
        .ok()
        .map(|t| Allowlist::parse(&t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("lattice-policy-{name}-{}", std::process::id()));
        drop(std::fs::remove_file(&path));
        path
    }

    fn write(path: &PathBuf, decks: &[u8]) {
        let mut list = Allowlist::default();
        for &d in decks {
            list.add(id(d), "deck");
        }
        std::fs::write(path, list.to_text()).unwrap();
    }

    #[tokio::test]
    async fn only_listed_nodes_may_connect() {
        let policy = PeerPolicy::allow_list(vec![id(1)]);
        assert!(policy.permits(&id(1)).await);
        assert!(!policy.permits(&id(2)).await);
    }

    /// specs/01-pairing.md, rule 13: an added line applies without a restart, and an
    /// unknown NodeId rereads at most once per second.
    #[tokio::test]
    async fn an_unknown_node_rereads_the_file_at_most_once_per_second() {
        let path = scratch("reread");
        let policy = PeerPolicy::allow_file(path.clone());
        assert!(!policy.permits(&id(1)).await, "no file allows no one");
        write(&path, &[1]);
        assert!(
            !policy.permits(&id(1)).await,
            "the reread slot was used just now"
        );
        tokio::time::sleep(UNKNOWN_REREAD).await;
        assert!(policy.permits(&id(1)).await);
        assert!(!policy.permits(&id(2)).await);
        std::fs::remove_file(&path).unwrap();
    }

    /// specs/01-pairing.md, Invariant 10 (policy half; the connection half is in host tests).
    #[tokio::test]
    async fn a_deleted_allowlist_line_is_refused_and_never_rewritten() {
        let path = scratch("revoke");
        write(&path, &[1, 2]);
        let policy = PeerPolicy::allow_file(path.clone());
        assert!(policy.permits(&id(1)).await);
        let follow = tokio::spawn({
            let p = policy.clone();
            async move { p.follow().await }
        });
        let revoked = tokio::spawn({
            let p = policy.clone();
            async move { p.revoked(id(1)).await }
        });
        write(&path, &[2]);
        tokio::time::timeout(Duration::from_secs(2), revoked)
            .await
            .expect("revoked within 2 s")
            .unwrap();
        assert!(!policy.permits(&id(1)).await);
        assert!(policy.permits(&id(2)).await);
        // The next pairing merges into the file as it is: deck 1 stays gone.
        crate::DecksFile::new(path.clone())
            .add(id(3), "new")
            .unwrap();
        tokio::time::sleep(ALLOWLIST_POLL * 2).await;
        assert!(!policy.permits(&id(1)).await, "never written back");
        assert!(policy.permits(&id(3)).await);
        follow.abort();
        std::fs::remove_file(&path).unwrap();
    }
}
