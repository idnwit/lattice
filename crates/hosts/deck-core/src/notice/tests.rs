//! Input notice counting (specs/core/01-connectivity.md › Input notice).

use std::time::Duration;

use lattice_app::view::{EventKind, KeyPress};
use lattice_transport::{PathInfo, PathKind};

use super::*;

const PANE: u64 = 7;

fn path() -> PathInfo {
    PathInfo::new(PathKind::Relay, Duration::from_millis(3))
}

fn up() -> LinkPhase {
    LinkPhase::Up(path())
}

fn stalled() -> LinkPhase {
    LinkPhase::Stalled(path())
}

/// Notices after `inputs` given in `phase`.
fn typed(phase: LinkPhase, inputs: &[&str]) -> Notices {
    let mut n = Notices::default();
    n.link(phase);
    for i in inputs {
        n.input(PANE, phase, (*i).to_owned());
    }
    n
}

fn shown(n: &Notices) -> Option<(NoticeKind, String, String, bool)> {
    n.notice(PANE)
        .map(|n| (n.kind(), n.text(), n.inputs(), n.dismissable()))
}

#[test]
fn input_while_up_shows_no_notice() {
    assert_eq!(shown(&typed(up(), &["ls"])), None);
}

#[test]
fn input_since_the_stall_began_is_in_flight() {
    let n = typed(stalled(), &["git status", "cargo build"]);
    let want = (
        NoticeKind::InFlight,
        "stalled · 2 inputs in flight · arrives in order when the link recovers".to_owned(),
        "git status · cargo build".to_owned(),
        false,
    );
    assert_eq!(shown(&n), Some(want));
}

#[test]
fn input_before_the_stall_never_counts() {
    let mut n = typed(up(), &["ls", "pwd"]);
    n.link(stalled());
    n.input(PANE, stalled(), "make".to_owned());
    assert_eq!(n.notice(PANE).map(|n| n.count()), Some(1));
}

#[test]
fn recovery_clears_the_in_flight_notice() {
    let mut n = typed(stalled(), &["git status"]);
    n.link(up());
    assert_eq!(shown(&n), None, "stalled → up: input arrived in order");
}

#[test]
fn a_lost_link_turns_in_flight_into_not_delivered() {
    let mut n = typed(stalled(), &["git status", "cargo build"]);
    n.link(LinkPhase::Lost);
    let want = (
        NoticeKind::LinkLost,
        "link lost · 2 inputs not delivered · not resent".to_owned(),
        "git status · cargo build".to_owned(),
        true,
    );
    assert_eq!(shown(&n), Some(want));
    n.link(LinkPhase::Connecting);
    n.link(up());
    assert!(
        shown(&n).is_some(),
        "a new link never clears it: only Dismiss"
    );
}

#[test]
fn input_while_offline_is_not_delivered() {
    for phase in [LinkPhase::Connecting, LinkPhase::Lost] {
        let n = typed(phase, &["ls"]);
        let want = (
            NoticeKind::Offline,
            "deck.offline · 1 input not delivered · not resent".to_owned(),
            "ls".to_owned(),
            true,
        );
        assert_eq!(shown(&n), Some(want), "case={phase:?}");
    }
}

#[test]
fn offline_input_after_a_loss_reads_link_lost() {
    let mut n = typed(stalled(), &["a"]);
    n.link(LinkPhase::Lost);
    n.input(PANE, LinkPhase::Lost, "b".to_owned());
    let got = n.notice(PANE).map(|n| (n.kind(), n.count(), n.inputs()));
    assert_eq!(got, Some((NoticeKind::LinkLost, 2, "a · b".to_owned())));
}

#[test]
fn the_in_flight_notice_shows_over_the_not_delivered_one() {
    let mut n = typed(LinkPhase::Lost, &["a"]);
    n.link(stalled());
    n.input(PANE, stalled(), "b".to_owned());
    let got = n.notice(PANE).map(|n| (n.kind(), n.count()));
    assert_eq!(got, Some((NoticeKind::InFlight, 1)));
    n.link(up());
    let got = n.notice(PANE).map(|n| (n.kind(), n.count()));
    assert_eq!(
        got,
        Some((NoticeKind::Offline, 1)),
        "the older one shows again"
    );
}

#[test]
fn the_notice_lists_the_last_three_inputs() {
    let n = typed(stalled(), &["one", "two", "three", "four", ""]);
    let got = n.notice(PANE).map(|n| (n.count(), n.inputs()));
    assert_eq!(got, Some((5, "three · four · (empty line) · …".to_owned())));
}

#[test]
fn dismiss_empties_the_not_delivered_list() {
    let mut n = typed(LinkPhase::Lost, &["a", "b"]);
    n.dismiss(PANE);
    assert_eq!(shown(&n), None);
    n.input(PANE, LinkPhase::Lost, "c".to_owned());
    assert_eq!(
        n.notice(PANE).map(|n| n.count()),
        Some(1),
        "counts start over"
    );
}

#[test]
fn a_closed_instance_loses_its_notice() {
    let mut n = typed(LinkPhase::Lost, &["a"]);
    n.input(8, LinkPhase::Lost, "b".to_owned());
    n.retain(|iid| iid == 8);
    assert_eq!(shown(&n), None);
    assert_eq!(n.notices().keys().copied().collect::<Vec<_>>(), [8]);
}

#[test]
fn panes_count_apart() {
    let mut n = typed(stalled(), &["a", "b"]);
    n.input(8, stalled(), "c".to_owned());
    let got: Vec<(u64, usize)> = n.notices().iter().map(|(i, n)| (*i, n.count())).collect();
    assert_eq!(got, [(PANE, 2), (8, 1)]);
}

#[test]
fn input_labels_name_keys_submits_and_presses() {
    let key = |key: &str, ctrl: bool, shift: bool| {
        EventKind::Key(KeyPress {
            key: key.to_owned(),
            ctrl,
            alt: false,
            shift,
            meta: false,
        })
    };
    let cases = [
        (
            EventKind::Submit("git status".to_owned()),
            Some("git status"),
        ),
        (key("g", false, false), Some("g")),
        (key("c", true, false), Some("ctrl+c")),
        (key("G", false, true), Some("G")),
        (key("Enter", false, false), Some("enter")),
        (key("Tab", false, true), Some("shift+tab")),
        (EventKind::Press, Some("press")),
        (EventKind::Resize { cols: 80, rows: 24 }, None),
    ];
    for (kind, want) in cases {
        assert_eq!(input_label(&kind).as_deref(), want, "case={kind:?}");
    }
}
