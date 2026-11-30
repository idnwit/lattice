//! `files` unit tests: the worker-files owner.

use std::path::{Path, PathBuf};
use std::time::Duration;

use lattice_control::{ConfigFile, Layers};
use lattice_files::DirLock;
use lattice_worker::Allowlist;

use super::*;

/// Longer than any answer of a live owner here; a call past it hangs.
const NO_HANG: Duration = Duration::from_secs(2);

fn id(seed: u8) -> NodeId {
    lattice_key::NodeKey::from_secret(lattice_key::SecretKeyBytes::new([seed; 32])).node_id()
}

/// A running owner on a fresh `worker/` dir.
fn start(name: &str) -> (PathBuf, WorkerFiles) {
    let root = std::env::temp_dir().join(format!("latticed-files-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    let layers = Layers::new("h".into());
    let config = ConfigStore::load(worker.join("config.toml"), layers, lock).unwrap();
    let (files, _) = WorkerFiles::start(config, DecksFile::new(worker.join("decks"))).unwrap();
    (root, files)
}

fn set_name(value: &str) -> Request {
    Request::ConfigSet {
        key: "name".into(),
        value: value.into(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// specs/10-settings.md, Invariant 3 and rule 34: writes queued together run one at a
/// time, in queue order. Each reply sees its own write, and the last one stays.
#[tokio::test]
async fn concurrent_writes_stay_serialized_and_in_order() {
    let (root, files) = start("order");
    let mut answers = Vec::new();
    for n in 0..FILES_QUEUE {
        let (reply, answer) = oneshot::channel();
        let req = set_name(&format!("n{n}"));
        files.cmds.send(Cmd::Control { req, reply }).await.unwrap();
        answers.push(answer);
    }
    for (n, answer) in answers.into_iter().enumerate() {
        let Reply::Config { entries } = answer.await.unwrap() else {
            panic!("case={n}: not a config reply");
        };
        assert_eq!(entries[0].value(), format!("n{n}"), "case={n}");
    }
    let last = FILES_QUEUE - 1;
    let text = std::fs::read_to_string(root.join("worker/config.toml")).unwrap();
    assert_eq!(text, format!("name = \"n{last}\"\n"));
    assert_eq!(files.current().name(), format!("n{last}"));
    std::fs::remove_dir_all(root).unwrap();
}

/// specs/01-pairing.md, rule 13: concurrent pairings each land in `worker/decks`, beside
/// config writes, and no temporary file stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_adds_keep_every_deck_and_leave_no_temporary_file() {
    let (root, files) = start("adds");
    let tasks: Vec<_> = (1..=8u8)
        .map(|seed| {
            let files = files.clone();
            tokio::spawn(async move {
                files.add_deck(id(seed), "deck".to_owned()).await.unwrap();
                files.control(set_name(&format!("w{seed}"))).await.unwrap();
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    let text = std::fs::read_to_string(root.join("worker/decks")).unwrap();
    assert_eq!(Allowlist::parse(&text).decks().count(), 8);
    let left = names(&root.join("worker"));
    assert!(!left.iter().any(|n| n.ends_with(".tmp")), "names={left:?}");
    std::fs::remove_dir_all(root).unwrap();
}

/// A handle whose owner is gone: every call fails at once.
fn orphan() -> (WorkerFiles, mpsc::Receiver<Cmd>) {
    let file = ConfigFile::parse("").unwrap();
    let (_, resolved) = watch::channel(Layers::new("h".into()).resolve(&file));
    let (cmds, queue) = mpsc::channel(1);
    (WorkerFiles { cmds, resolved }, queue)
}

/// No call waits forever once the owner ended: before it took the command, or while it
/// ran it.
#[tokio::test]
async fn calls_fail_and_never_hang_once_the_owner_ends() {
    let (files, queue) = orphan();
    drop(queue);
    let calls = async {
        assert_eq!(files.control(Request::ConfigList).await, None);
        assert!(!files.reload().await);
        assert_eq!(
            files
                .pin_first_contact("r.example.com:7400".parse().unwrap(), id(1))
                .await,
            None
        );
        let err = files.add_deck(id(2), "d".into()).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    };
    tokio::time::timeout(NO_HANG, calls)
        .await
        .expect("ended before the command");

    let (files, mut queue) = orphan();
    let owner = std::thread::spawn(move || {
        // Takes one command, then ends without an answer, as a panicking owner would.
        drop(queue.blocking_recv());
    });
    let call = tokio::time::timeout(NO_HANG, files.control(Request::ConfigList)).await;
    assert_eq!(call, Ok(None), "ended while running the command");
    owner.join().unwrap();
    let watcher = tokio::time::timeout(NO_HANG, watch_config(files)).await;
    assert_eq!(watcher, Ok(()), "the config poll stops");
}

/// specs/10-settings.md, rule 34: `serve` sees the end of the owner thread, a panic
/// included, and exits.
#[tokio::test]
async fn the_owner_end_is_seen_after_a_panic_or_the_last_handle() {
    let panicked = spawn_owner(|| panic!("owner panics")).unwrap();
    let seen = tokio::time::timeout(NO_HANG, panicked.wait()).await;
    assert_eq!(seen, Ok(()), "a panic ends the owner");

    let root = std::env::temp_dir().join(format!("latticed-files-end-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    let config = ConfigStore::load(worker.join("config.toml"), Layers::new("h".into()), lock);
    let (files, ended) =
        WorkerFiles::start(config.unwrap(), DecksFile::new(worker.join("decks"))).unwrap();
    drop(files);
    let seen = tokio::time::timeout(NO_HANG, ended.wait()).await;
    assert_eq!(seen, Ok(()), "the last handle gone ends the owner");
    std::fs::remove_dir_all(root).unwrap();
}

/// specs/01-pairing.md, Files: `latticed` removes crash leftovers in `worker/` and
/// `worker/packages/` once it holds the lock.
#[test]
fn leftovers_are_removed_at_start() {
    let root = std::env::temp_dir().join(format!("latticed-files-left-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    std::fs::create_dir(worker.join("packages")).unwrap();
    std::fs::write(worker.join(".decks.1.0.tmp"), b"x").unwrap();
    std::fs::write(worker.join("packages/.ab.lpkg.2.5.tmp"), b"x").unwrap();
    remove_leftovers(&lock, &worker);
    assert_eq!(names(&worker), ["packages"]);
    assert!(names(&worker.join("packages")).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}
