//! `Pair` on the control socket (specs/core/01-connectivity.md, rules 1–4).

use super::*;
use crate::config::ConfigStore;
use lattice_control::Layers;
use lattice_files::DirLock;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::LinkConfig;
use lattice_sync_proto::PAIR_TTL;
use lattice_worker::DecksFile;

fn me() -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id()
}

/// A running daemon's pairing over a direct link on loopback and a fresh data dir.
async fn bound(name: &str) -> (std::path::PathBuf, Arc<Pairing>) {
    let root = std::env::temp_dir().join(format!("latticed-pair-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    let store = ConfigStore::load(
        worker.join("config.toml"),
        Layers::new("build-01".into()),
        lock,
    )
    .unwrap();
    let (files, _) = WorkerFiles::start(store, DecksFile::new(worker.join("decks"))).unwrap();
    let cfg = LinkConfig::direct(
        NodeKey::from_secret(SecretKeyBytes::new([1; 32])),
        "127.0.0.1:0".parse().unwrap(),
    )
    .unwrap();
    let link = lattice_link::bind(cfg).await.unwrap().1;
    let save_files = files.clone();
    let save: lattice_worker::SaveFn = Arc::new(move |deck, name| {
        let files = save_files.clone();
        Box::pin(async move { files.add_deck(deck, name).await })
    });
    let open = lattice_worker::Pairing::spawn(save);
    (root, Arc::new(Pairing::new(me(), link, files, open)))
}

/// Rule 5 of the CLI: `Pair` before the transport is bound waits, then fails with
/// `pair.timeout` at `PAIR_TIMEOUT`.
#[tokio::test(start_paused = true)]
async fn a_daemon_that_never_binds_times_out() {
    let (_tx, slot) = watch::channel(None);
    let started = Instant::now();
    let reply = pair(slot, None).await;
    assert_eq!(reply, Reply::failed("pair.timeout"));
    assert_eq!(started.elapsed(), PAIR_TIMEOUT);
}

/// Rules 1 and 4: `Pair` answers connect info for this worker, and opens the pairing.
#[tokio::test]
async fn pair_answers_connect_info_naming_this_worker() {
    let (root, pairing) = bound("info").await;
    let (_tx, slot) = watch::channel(Some(pairing.clone()));
    let Reply::Connect { info } = pair(slot, Some("ci-box".to_owned())).await else {
        panic!("expected connect info");
    };
    let info = ConnectInfo::decode(&info).unwrap();
    assert_eq!(info.worker(), me(), "the contact names this worker");
    assert!(pairing.open.is_open().await, "the pairing is open");
    std::fs::remove_dir_all(root).unwrap();
}

/// Rule 1: a new `Pair` replaces the open pairing at once, with a fresh id and key.
#[tokio::test]
async fn a_new_pair_replaces_the_open_one() {
    let (root, pairing) = bound("replace").await;
    let (_tx, slot) = watch::channel(Some(pairing));
    let mut codes = Vec::new();
    for _ in 0..2 {
        let Reply::Connect { info } = pair(slot.clone(), None).await else {
            panic!("expected connect info");
        };
        codes.push(ConnectInfo::decode(&info).unwrap());
    }
    assert_ne!(codes[0].pair_id(), codes[1].pair_id());
    assert!(!codes[0].pair_key().matches(codes[1].pair_key()));
    std::fs::remove_dir_all(root).unwrap();
}

/// Rule 3: the TTL is the only thing that ends an unused pairing.
#[tokio::test(start_paused = true)]
async fn the_pairing_expires_after_the_ttl() {
    let (root, pairing) = bound("ttl").await;
    let (_tx, slot) = watch::channel(Some(pairing.clone()));
    assert!(matches!(pair(slot, None).await, Reply::Connect { .. }));
    tokio::time::advance(PAIR_TTL).await;
    assert!(!pairing.open.is_open().await);
    std::fs::remove_dir_all(root).unwrap();
}
