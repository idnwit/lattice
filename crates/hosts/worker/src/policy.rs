//! Who may connect (03-identity-security.md, Access control rule 1; specs/core/01-connectivity.md,
//! rules 12–13 and 15).
//!
//! With the allowlist file, one task owns its cache and its rereads: the
//! [`AllowlistFollower`]. Policy clones read the cache through a `watch` and ask the follower
//! for a reread over a bounded queue, each with a oneshot reply (architecture.md › Ownership).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use lattice_key::NodeId;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::allowlist::Allowlist;

/// How often the allowlist file is reread for edits (specs/core/01-connectivity.md, rule 15: a
/// revocation applies within 2 s; proposed). Polling also sees editors that save by rename.
pub const ALLOWLIST_POLL: Duration = Duration::from_secs(1);

/// An unknown NodeId rereads the file at most this often (specs/core/01-connectivity.md, rule 13;
/// proposed).
pub const UNKNOWN_REREAD: Duration = Duration::from_secs(1);

/// Reread requests queued for the follower. A full queue makes the asker wait
/// (`send().await`). TBD: the spec sets no bound; is 16 right?
const REREAD_QUEUE: usize = 16;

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
    /// The decks in the allowlist file, cached and followed by its [`AllowlistFollower`].
    File {
        current: watch::Receiver<Allowlist>,
        rereads: mpsc::Sender<Reread>,
    },
}

/// An unknown NodeId asks for a reread; the reply says the cache is as fresh as the
/// reread slot allows.
#[derive(Debug)]
struct Reread {
    done: oneshot::Sender<()>,
}

/// The one owner of the allowlist cache: rereads `worker/decks` every [`ALLOWLIST_POLL`],
/// and on an unknown NodeId's request at most once per [`UNKNOWN_REREAD`].
#[derive(Debug)]
#[must_use = "without a running follower the allowlist is never reread"]
pub struct AllowlistFollower {
    path: PathBuf,
    current: watch::Sender<Allowlist>,
    rereads: mpsc::Receiver<Reread>,
    /// When an unknown NodeId last made us reread the file.
    last_reread: Option<Instant>,
}

impl PeerPolicy {
    /// Allows exactly these nodes.
    pub fn allow_list(nodes: Vec<NodeId>) -> Self {
        Self {
            mode: Mode::List(nodes.into_iter().collect()),
        }
    }

    /// Allows the decks listed in the allowlist file at `path` (`worker/decks`). A missing
    /// file allows no one. Reads the file once now; run [`AllowlistFollower::follow`] to keep
    /// it current and to answer rereads.
    pub fn allow_file(path: PathBuf) -> (Self, AllowlistFollower) {
        let list = read_sync(&path).unwrap_or_default();
        let (current, view) = watch::channel(list);
        let (asks, rereads) = mpsc::channel(REREAD_QUEUE);
        let policy = Self {
            mode: Mode::File {
                current: view,
                rereads: asks,
            },
        };
        let follower = AllowlistFollower {
            path,
            current,
            rereads,
            last_reread: None,
        };
        (policy, follower)
    }

    /// The allowlist as the cache holds it, updated on each change; `None` for a fixed list.
    /// `latticed` pushes its decks to the link's trusted set (15-link.md › Handle).
    pub fn paired(&self) -> Option<watch::Receiver<Allowlist>> {
        match &self.mode {
            Mode::File { current, .. } => Some(current.clone()),
            Mode::List(_) => None,
        }
    }

    /// True when `peer` may connect. An unknown peer asks the follower to reread the file
    /// first (at most once per [`UNKNOWN_REREAD`]), so a line added by hand applies without
    /// a restart. Once the follower ended, the cache answers alone.
    pub async fn permits(&self, peer: &NodeId) -> bool {
        match &self.mode {
            Mode::List(allowed) => allowed.contains(peer),
            Mode::File { current, rereads } => {
                if current.borrow().contains(peer) {
                    return true;
                }
                let (done, reply) = oneshot::channel();
                if rereads.send(Reread { done }).await.is_ok() {
                    // An error: the follower ended before it answered; the cache stays.
                    drop(reply.await);
                }
                current.borrow().contains(peer)
            }
        }
    }

    /// Resolves once `peer` is no longer allowed: its open connections must close
    /// (rule 13). Never resolves for a fixed list.
    pub async fn revoked(&self, peer: NodeId) {
        let Mode::File { current, .. } = &self.mode else {
            return std::future::pending().await;
        };
        let mut rx = current.clone();
        loop {
            if !rx.borrow_and_update().contains(&peer) {
                return;
            }
            if rx.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }
}

impl AllowlistFollower {
    /// Rereads the allowlist file every [`ALLOWLIST_POLL`] and answers reread requests.
    /// Returns once every [`PeerPolicy`] clone is gone.
    pub async fn follow(mut self) {
        let start = Instant::now() + ALLOWLIST_POLL;
        let mut poll = tokio::time::interval_at(start, ALLOWLIST_POLL);
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = poll.tick() => self.reread().await,
                ask = self.rereads.recv() => match ask {
                    Some(ask) => self.on_reread(ask).await,
                    None => return,
                },
            }
        }
    }

    /// Rereads for an unknown NodeId when the last such reread is old enough, then answers.
    async fn on_reread(&mut self, ask: Reread) {
        let now = Instant::now();
        let free = self
            .last_reread
            .is_none_or(|t| now.saturating_duration_since(t) >= UNKNOWN_REREAD);
        if free {
            self.last_reread = Some(now);
            self.reread().await;
        }
        if ask.done.send(()).is_err() {
            tracing::debug!("reread asker gone before the answer");
        }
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

    /// specs/core/01-connectivity.md, rule 13: an added line applies without a restart, and an
    /// unknown NodeId rereads at most once per second.
    #[tokio::test]
    async fn an_unknown_node_rereads_the_file_at_most_once_per_second() {
        let path = scratch("reread");
        let (policy, follower) = PeerPolicy::allow_file(path.clone());
        let follow = tokio::spawn(follower.follow());
        assert!(!policy.permits(&id(1)).await, "no file allows no one");
        write(&path, &[1]);
        assert!(
            !policy.permits(&id(1)).await,
            "the reread slot was used just now"
        );
        tokio::time::sleep(UNKNOWN_REREAD).await;
        assert!(policy.permits(&id(1)).await);
        assert!(!policy.permits(&id(2)).await);
        follow.abort();
        std::fs::remove_file(&path).unwrap();
    }

    /// The `Reread` request: an unknown NodeId's answer waits for the follower's reread, so
    /// a line added before the request applies to it, long before the next poll.
    /// Characterization of rule 13: the pre-change `permits` reread the file itself, so it
    /// passed there too.
    #[tokio::test]
    async fn a_reread_request_answers_after_the_follower_read_the_file() {
        let path = scratch("request");
        let (policy, follower) = PeerPolicy::allow_file(path.clone());
        write(&path, &[1]);
        let follow = tokio::spawn(follower.follow());
        let asked = tokio::time::timeout(ALLOWLIST_POLL / 2, policy.permits(&id(1))).await;
        assert_eq!(asked, Ok(true), "answered by the request, not the poll");
        follow.abort();
        std::fs::remove_file(&path).unwrap();
    }

    /// An ended follower never leaves `permits` waiting: the cache answers alone.
    #[tokio::test]
    async fn permits_never_hangs_once_the_follower_ended() {
        let path = scratch("ended");
        write(&path, &[1]);
        let (policy, follower) = PeerPolicy::allow_file(path.clone());
        let follow = tokio::spawn(follower.follow());
        follow.abort();
        drop(follow.await);
        write(&path, &[1, 2]);
        let asked = tokio::time::timeout(Duration::from_secs(1), async {
            (policy.permits(&id(1)).await, policy.permits(&id(2)).await)
        })
        .await;
        assert_eq!(asked, Ok((true, false)), "cache only, no hang");
        std::fs::remove_file(&path).unwrap();
    }

    /// specs/core/01-connectivity.md, Invariant 10 (policy half; the connection half is in host tests).
    #[tokio::test]
    async fn a_deleted_allowlist_line_is_refused_and_never_rewritten() {
        let path = scratch("revoke");
        write(&path, &[1, 2]);
        let (policy, follower) = PeerPolicy::allow_file(path.clone());
        assert!(policy.permits(&id(1)).await);
        let follow = tokio::spawn(follower.follow());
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
