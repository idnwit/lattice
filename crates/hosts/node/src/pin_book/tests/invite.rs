//! The invite of a worker's book, with time passed in.

use super::*;
use crate::pending::PAIR_INVITE_TTL;
use std::sync::mpsc::TryRecvError;

/// A worker data dir with a book over it.
fn worker() -> (tempfile::TempDir, PinBook<Fake>, Receiver<Call>) {
    let dir = tempfile::tempdir().expect("data dir");
    let chain = Chain::direct(std::net::SocketAddr::from(([203, 0, 113, 1], 9)));
    let config = Config::new(Role::Worker, vec![chain], None).expect("config");
    save_config(dir.path(), &config).expect("save");
    let (calls, log) = sync_channel(32);
    let fake = Fake {
        calls,
        reject: None,
    };
    let book = PinBook::new(dir.path().into(), TTL, fake);
    (dir, book, log)
}

struct Opened {
    id: u64,
    payload: String,
    outcome: Receiver<InviteOutcome>,
    secret: PairingSecret,
}

fn open(book: &mut PinBook<Fake>, log: &Receiver<Call>, now: Instant) -> Opened {
    let (reply, outcome) = sync_channel(1);
    let (id, payload) = book.open_invite(now, reply).expect("open");
    let opened = calls(log).pop();
    let Some(Call::Invite(Some(secret))) = opened else {
        panic!("case=installed_secret");
    };
    assert!(payload.contains(&secret.to_hex()), "case=payload");
    Opened {
        id,
        payload,
        outcome,
        secret,
    }
}

fn name(text: &str) -> PeerName {
    PeerName::new(text).expect("name")
}

#[test]
fn the_holder_is_saved_at_its_connection_under_its_name() {
    let (dir, mut book, log) = worker();
    let before = bytes(&dir);
    let now = Instant::now();
    let invite = open(&mut book, &log, now);
    assert_eq!(
        book.next_deadline(),
        Some(now + PAIR_INVITE_TTL),
        "case=ttl"
    );
    book.accepted(peer(1), name("laptop"));
    book.accepted(peer(2), name("other"));
    assert_eq!(bytes(&dir), before, "case=nothing_before_the_connection");
    book.noticed(peer(2));
    assert_eq!(invite.outcome.try_recv(), Err(TryRecvError::Empty));
    book.noticed(peer(1));
    let paired = InviteOutcome::Paired {
        peer: peer(1),
        name: "laptop".into(),
    };
    assert_eq!(invite.outcome.try_recv(), Ok(paired), "case=outcome");
    assert_eq!(calls(&log), [Call::Keep(peer(1)), Call::Invite(None)]);
    let saved = load_config(dir.path()).expect("saved");
    let want = PeerPin::new(peer(1), Some("laptop".into()), Vec::new()).expect("pin");
    assert_eq!(saved.peers(), [want], "case=written");
    let file = String::from_utf8(bytes(&dir)).expect("utf8");
    assert!(!file.contains(&invite.secret.to_hex()), "case=no_secret");
    assert!(invite.payload.contains("\"secret\""), "case=shown");
}

#[test]
fn an_invite_ends_on_time_replacement_or_close() {
    let now = Instant::now();
    for case in ["timeout", "replaced", "closed"] {
        let (dir, mut book, log) = worker();
        let before = bytes(&dir);
        let invite = open(&mut book, &log, now);
        book.accepted(peer(1), name(""));
        let want = match case {
            "timeout" => {
                book.expire(now + PAIR_INVITE_TTL - Duration::from_millis(1));
                assert_eq!(invite.outcome.try_recv(), Err(TryRecvError::Empty));
                book.expire(now + PAIR_INVITE_TTL);
                InviteOutcome::Timeout
            }
            "replaced" => {
                let (reply, _newer) = sync_channel(1);
                book.open_invite(now, reply).expect("newer");
                InviteOutcome::Replaced
            }
            _ => {
                book.close_invite(invite.id);
                InviteOutcome::Timeout
            }
        };
        assert_eq!(invite.outcome.try_recv(), Ok(want), "case={case}");
        let undone = calls(&log);
        assert!(
            undone.starts_with(&[Call::Remove(peer(1)), Call::Invite(None)]),
            "case={case} {undone:?}"
        );
        book.noticed(peer(1));
        assert_eq!(bytes(&dir), before, "case={case}_nothing_written");
    }
}

#[test]
fn closing_a_replaced_invite_leaves_the_newer_one_open() {
    let (_dir, mut book, log) = worker();
    let now = Instant::now();
    let old = open(&mut book, &log, now);
    let newer = open(&mut book, &log, now);
    assert_ne!(old.secret, newer.secret, "case=fresh");
    book.close_invite(old.id);
    assert_eq!(newer.outcome.try_recv(), Err(TryRecvError::Empty));
    assert!(calls(&log).is_empty(), "case=untouched");
}

#[test]
fn a_failed_write_reports_config_io_and_forgets_the_deck() {
    let (dir, mut book, log) = worker();
    let before = bytes(&dir);
    let invite = open(&mut book, &log, Instant::now());
    book.accepted(peer(1), name("laptop"));
    let writable = std::fs::metadata(dir.path()).expect("dir").permissions();
    let read_only = std::fs::Permissions::from_mode(0o500);
    std::fs::set_permissions(dir.path(), read_only).expect("chmod");
    book.noticed(peer(1));
    std::fs::set_permissions(dir.path(), writable).expect("restore");
    let failed = InviteOutcome::Failed { code: "config.io" };
    assert_eq!(invite.outcome.try_recv(), Ok(failed));
    assert_eq!(calls(&log), [Call::Remove(peer(1)), Call::Invite(None)]);
    assert_eq!(bytes(&dir), before, "case=nothing_written");
}

#[test]
fn a_deck_opens_no_invite() {
    let (_dir, mut book, log) = book(&[], None);
    let (reply, _outcome) = sync_channel(1);
    let error = book.open_invite(Instant::now(), reply).expect_err("deck");
    assert_eq!(error.code(), "node.not_running");
    assert!(calls(&log).is_empty(), "case=nothing_opened");
}
