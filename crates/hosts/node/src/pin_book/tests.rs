use super::*;
use lattice_identity::NodeKey;
use lattice_link_contract::{PairingProof, PairingSecret, PeerAddr, PeerName};
use lattice_pairing::{CONFIG_FILE, Config, Role, save_config};
use std::os::unix::fs::PermissionsExt as _;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

const TTL: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Install(NodeId, Vec<Chain>),
    Remove(NodeId),
    Keep(NodeId),
    Invite(Option<PairingSecret>),
}

#[derive(Debug)]
struct Fake {
    calls: SyncSender<Call>,
    reject: Option<LivePinError>,
}

impl PinInstaller for Fake {
    fn install(
        &mut self,
        peer: NodeId,
        chains: Vec<Chain>,
        _proof: Option<PairingProof>,
    ) -> Result<(), LivePinError> {
        self.calls
            .try_send(Call::Install(peer, chains))
            .expect("room");
        self.reject.map_or(Ok(()), Err)
    }

    fn remove(&mut self, peer: NodeId) {
        self.calls.try_send(Call::Remove(peer)).expect("room");
    }

    fn keep(&mut self, peer: NodeId) {
        self.calls.try_send(Call::Keep(peer)).expect("room");
    }

    fn invite(&mut self, secret: Option<PairingSecret>) {
        self.calls.try_send(Call::Invite(secret)).expect("room");
    }
}

fn peer(seed: u8) -> NodeId {
    NodeKey::from_seed([seed; 32]).node_id()
}

fn pin(seed: u8, port: u16) -> PeerPin {
    let id = peer(seed);
    let chain = Chain::direct(std::net::SocketAddr::from(([203, 0, 113, 10], port)));
    PeerPin::new(id, None, vec![PeerAddr::new(id, chain)])
        .expect("pin")
        .with_secret(Some(PairingSecret::from_bytes([seed; 16])))
}

/// What the file holds of [`pin`].
fn stored(seed: u8, port: u16) -> PeerPin {
    pin(seed, port).with_secret(None)
}

fn installed(seed: u8, port: u16) -> Call {
    Call::Install(peer(seed), pin(seed, port).chains())
}

/// A deck data dir that already holds `saved`.
fn book(
    saved: &[PeerPin],
    reject: Option<LivePinError>,
) -> (tempfile::TempDir, PinBook<Fake>, Receiver<Call>) {
    let dir = tempfile::tempdir().expect("data dir");
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("config");
    for pin in saved {
        config.upsert_peer(pin.clone()).expect("upsert");
    }
    save_config(dir.path(), &config).expect("save");
    let (calls, log) = sync_channel(32);
    let book = PinBook::new(dir.path().into(), TTL, Fake { calls, reject });
    (dir, book, log)
}

fn bytes(dir: &tempfile::TempDir) -> Vec<u8> {
    std::fs::read(dir.path().join(CONFIG_FILE)).expect("bytes")
}

fn state(book: &PinBook<Fake>, seed: u8) -> Option<PinState> {
    book.states().borrow().get(&peer(seed)).copied()
}

fn calls(log: &Receiver<Call>) -> Vec<Call> {
    log.try_iter().collect()
}

#[test]
fn a_pin_is_written_only_once_its_peer_connects() {
    let (dir, mut book, log) = book(&[], None);
    let before = bytes(&dir);
    let now = Instant::now();
    book.add(now, pin(1, 1000)).expect("add");
    assert_eq!(bytes(&dir), before, "case=nothing_written");
    assert_eq!(
        state(&book, 1),
        Some(PinState::Pending {
            deadline: now + TTL
        })
    );
    assert_eq!(calls(&log), [installed(1, 1000)], "case=installed");
    book.noticed(peer(1));
    assert_eq!(bytes(&dir), before, "case=an_old_connection_saves_nothing");
    book.connected(peer(1));
    assert_eq!(state(&book, 1), Some(PinState::Paired));
    let saved = load_config(dir.path()).expect("saved");
    assert_eq!(saved.peers(), [stored(1, 1000)], "case=written");
    assert_eq!(calls(&log), [installed(1, 1000)], "case=proof_cleared");
    assert_eq!(book.next_deadline(), None, "case=settled");
    book.expire(now + TTL);
    assert!(calls(&log).is_empty(), "case=never_expires");
}

#[test]
fn expiry_drops_only_that_peer_and_writes_nothing() {
    let (dir, mut book, log) = book(&[pin(1, 1000)], None);
    let before = bytes(&dir);
    let now = Instant::now();
    book.add(now, pin(2, 2000)).expect("add");
    calls(&log);
    book.expire(now + TTL);
    assert_eq!(calls(&log), [Call::Remove(peer(2))], "case=removed");
    assert_eq!(state(&book, 2), Some(PinState::Expired { kept: false }));
    assert_eq!(bytes(&dir), before, "case=nothing_written");
    book.connected(peer(2));
    assert_eq!(bytes(&dir), before, "case=too_late");
}

#[test]
fn a_failed_attempt_for_a_paired_peer_keeps_its_old_pin_and_addresses() {
    let (dir, mut book, log) = book(&[pin(1, 1000)], None);
    let before = bytes(&dir);
    let now = Instant::now();
    book.add(now, pin(1, 1001)).expect("add");
    book.add(now + TTL / 2, pin(1, 1002)).expect("again");
    book.expire(now + TTL);
    assert_eq!(
        calls(&log),
        [installed(1, 1001), installed(1, 1002)],
        "case=restarted"
    );
    book.expire(now + TTL + TTL / 2);
    assert_eq!(calls(&log), [installed(1, 1000)], "case=old_addresses");
    assert_eq!(state(&book, 1), Some(PinState::Expired { kept: true }));
    assert_eq!(bytes(&dir), before, "case=old_pin");
}

#[test]
fn a_write_that_fails_at_the_connection_takes_the_pin_back() {
    for (case, saved, kept, undo) in [
        ("new", vec![], false, Call::Remove(peer(1))),
        ("paired", vec![pin(1, 1000)], true, installed(1, 1000)),
    ] {
        let (dir, mut book, log) = book(&saved, None);
        let before = bytes(&dir);
        book.add(Instant::now(), pin(1, 1001)).expect("add");
        calls(&log);
        // A read-only data dir still reads but refuses the atomic write.
        let writable = std::fs::metadata(dir.path()).expect("dir").permissions();
        let read_only = std::fs::Permissions::from_mode(0o500);
        std::fs::set_permissions(dir.path(), read_only).expect("chmod");
        book.connected(peer(1));
        std::fs::set_permissions(dir.path(), writable).expect("restore");
        let code = "config.io";
        assert_eq!(
            state(&book, 1),
            Some(PinState::Failed { code, kept }),
            "case={case}"
        );
        assert_eq!(calls(&log), [undo], "case={case}");
        assert_eq!(bytes(&dir), before, "case={case}");
    }
}

#[test]
fn a_rejected_or_unusable_pin_changes_nothing() {
    let (dir, mut book, log) = book(&[], Some(LivePinError::Full));
    let before = bytes(&dir);
    let error = book
        .add(Instant::now(), pin(1, 1000))
        .expect_err("rejected");
    assert_eq!(error.code(), LivePinError::Full.code());
    let unusable = PeerPin::new(peer(2), None, Vec::new()).expect("pin");
    calls(&log);
    let error = book
        .add(Instant::now(), unusable.clone())
        .expect_err("no secret");
    assert_eq!(error.code(), "pair.json", "case=PAIR-49");
    let unusable = unusable.with_secret(Some(PairingSecret::from_bytes([2; 16])));
    let error = book.add(Instant::now(), unusable).expect_err("unusable");
    assert_eq!(error.code(), "config.parse");
    assert!(calls(&log).is_empty(), "case=never_installed");
    assert!(book.states().borrow().is_empty(), "case=no_state");
    assert_eq!(bytes(&dir), before);
}

#[test]
fn a_cancelled_attempt_restores_the_old_pin_and_reports_it_expired() {
    let (dir, mut book, log) = book(&[pin(1, 1000)], None);
    let before = bytes(&dir);
    book.add(Instant::now(), pin(1, 1001)).expect("add");
    book.add(Instant::now(), pin(2, 2000)).expect("new");
    calls(&log);
    book.cancel(peer(1));
    book.cancel(peer(2));
    book.cancel(peer(3));
    assert_eq!(
        calls(&log),
        [installed(1, 1000), Call::Remove(peer(2))],
        "case=restored"
    );
    assert_eq!(state(&book, 1), Some(PinState::Expired { kept: true }));
    assert_eq!(state(&book, 2), Some(PinState::Expired { kept: false }));
    assert_eq!(state(&book, 3), None, "case=unknown_peer");
    assert_eq!(book.next_deadline(), None, "case=no_deadline");
    book.connected(peer(1));
    assert_eq!(bytes(&dir), before, "case=nothing_written");
}

mod invite;
