//! The command queue on a full queue (specs/core/01-connectivity.md, rule 12a).

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use lattice_app::view::{EventKind, KeyPress};
use lattice_key::{NodeKey, SecretKeyBytes};
use nsh_core::platform::{Network, NetworkKind};

use super::*;

const PANE_IID: u64 = 7;

/// Polls `f` once: `Some` when it is ready at once. A sender that blocked would hang here.
fn now<F: Future>(f: F) -> Option<F::Output> {
    let mut cx = Context::from_waker(Waker::noop());
    match pin!(f).poll(&mut cx) {
        Poll::Ready(out) => Some(out),
        Poll::Pending => None,
    }
}

fn key(k: &str) -> UiEvent {
    UiEvent {
        key: 1,
        kind: EventKind::Key(KeyPress {
            key: k.to_owned(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }),
    }
}

fn resize() -> UiEvent {
    UiEvent {
        key: 1,
        kind: EventKind::Resize { cols: 80, rows: 24 },
    }
}

fn worker() -> PairedWorker {
    let id = NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id();
    PairedWorker {
        contact: lattice_sync_proto::Contact::new(id, "172.16.55.6:7441".parse().unwrap()),
        name: "build-01".to_owned(),
    }
}

fn close(iid: u64) -> Cmd {
    Cmd::Instance(InstanceCmd::Close { iid })
}

fn os(kind: NetworkKind) -> Seen {
    Seen::new(Network::new(kind), 0)
}

/// A short name of `cmd`, to compare orders.
fn name(cmd: &Cmd) -> String {
    match cmd {
        Cmd::Instance(InstanceCmd::Create { pane, .. }) => format!("create {pane}"),
        Cmd::Instance(InstanceCmd::Event { iid, event }) => match &event.kind {
            EventKind::Key(k) => format!("key {iid} {}", k.key),
            other => format!("event {iid} {other:?}"),
        },
        Cmd::Instance(InstanceCmd::Close { iid }) => format!("close {iid}"),
        Cmd::Worker(w) => format!("worker {}", w.name),
        Cmd::Dismiss(iid) => format!("dismiss {iid}"),
        Cmd::NetworkChanged => "network changed".to_owned(),
    }
}

/// Every command ready now, by name.
fn drain(cmds: &mut Cmds) -> Vec<String> {
    let mut got = Vec::new();
    while let Some(Some(cmd)) = now(cmds.recv()) {
        got.push(name(&cmd));
    }
    got
}

/// A queue of one, already full.
fn full() -> (CmdTx, Cmds) {
    let (tx, cmds) = bounded(1);
    tx.dismiss(1);
    (tx, cmds)
}

/// `send_or_later` on a full queue: the task under the owner runs [`CmdTx::send`]. `create`
/// takes the same path; a real `create` needs a `Builtin`, and the deck has no test link
/// to `lattice-builtin-apps`.
#[test]
fn close_and_worker_on_a_full_queue_wait_for_room_and_are_never_lost() {
    for (cmd, want) in [
        (close(PANE_IID), "close 7"),
        (Cmd::Worker(worker()), "worker build-01"),
    ] {
        let (tx, mut cmds) = full();
        let mut waiting = pin!(tx.send(cmd));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(
            waiting.as_mut().poll(&mut cx).is_pending(),
            "case={want}: no room yet"
        );
        assert_eq!(drain(&mut cmds), ["dismiss 1"], "case={want}");
        assert!(
            matches!(waiting.as_mut().poll(&mut cx), Poll::Ready(Ok(()))),
            "case={want}"
        );
        assert_eq!(drain(&mut cmds), [want], "case={want}");
    }
}

#[test]
fn a_waiting_send_gives_its_command_back_once_the_link_task_ended() {
    let (tx, cmds) = full();
    let mut waiting = pin!(tx.send(close(PANE_IID)));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(waiting.as_mut().poll(&mut cx).is_pending());
    drop(cmds);
    let back = match waiting.as_mut().poll(&mut cx) {
        Poll::Ready(Err(cmd)) => name(&cmd),
        _ => "none".to_owned(),
    };
    assert_eq!(back, "close 7", "unsent hears it: the pane goes");
}

#[test]
fn input_resize_and_dismiss_on_a_full_queue_are_dropped() {
    let (tx, mut cmds) = full();
    tx.event(PANE_IID, key("a"));
    tx.event(PANE_IID, resize());
    tx.dismiss(2);
    assert_eq!(drain(&mut cmds), ["dismiss 1"]);
}

#[test]
fn os_changes_on_a_full_queue_coalesce_into_one_network_change() {
    let (tx, mut cmds) = full();
    tx.os(os(NetworkKind::Wifi));
    assert_eq!(
        drain(&mut cmds),
        ["dismiss 1"],
        "the first value is no change"
    );
    tx.dismiss(2);
    for kind in [NetworkKind::None, NetworkKind::Wifi, NetworkKind::Cellular] {
        tx.os(os(kind));
    }
    let mut got = drain(&mut cmds);
    got.sort();
    assert_eq!(got, ["dismiss 2", "network changed"]);
    tx.os(os(NetworkKind::Cellular));
    assert_eq!(
        drain(&mut cmds),
        Vec::<String>::new(),
        "same value: no change"
    );
}

#[test]
fn a_change_back_to_the_first_value_is_still_a_network_change() {
    let (tx, mut cmds) = full();
    tx.os(os(NetworkKind::Wifi));
    tx.os(os(NetworkKind::None));
    tx.os(os(NetworkKind::Wifi));
    let mut got = drain(&mut cmds);
    got.sort();
    assert_eq!(got, ["dismiss 1", "network changed"]);
}

#[test]
fn no_sync_sender_blocks_on_a_full_queue() {
    let (tx, mut cmds) = full();
    for i in 0..1_000 {
        tx.event(PANE_IID, key("x"));
        tx.event(PANE_IID, resize());
        tx.dismiss(i);
        tx.os(os(NetworkKind::Wifi));
        // `send_or_later`'s first step; its wait runs in a task, never on the caller.
        assert!(matches!(
            tx.tx.try_send(close(i)),
            Err(TrySendError::Full(_))
        ));
    }
    assert_eq!(drain(&mut cmds), ["dismiss 1"]);
}

#[test]
fn queued_commands_keep_their_order() {
    let (tx, mut cmds) = bounded(8);
    // Dismiss stands in for `create`: a real `create` needs a `Builtin`, and the deck has no
    // test link to `lattice-builtin-apps`. Both are a plain `try_send` while there is room.
    tx.dismiss(0);
    tx.event(PANE_IID, key("a"));
    tx.event(PANE_IID, resize());
    tx.dismiss(PANE_IID);
    tx.event(PANE_IID, key("b"));
    assert!(now(tx.send(close(PANE_IID))).is_some_and(|r| r.is_ok()));
    assert!(now(tx.send(Cmd::Worker(worker()))).is_some_and(|r| r.is_ok()));
    let want = [
        "dismiss 0",
        "key 7 a",
        "event 7 Resize { cols: 80, rows: 24 }",
        "dismiss 7",
        "key 7 b",
        "close 7",
        "worker build-01",
    ];
    assert_eq!(drain(&mut cmds), want);
}

#[test]
fn the_queue_ends_once_every_sender_dropped() {
    let (tx, mut cmds) = bounded(1);
    drop(tx);
    assert!(matches!(now(cmds.recv()), Some(None)));
}
