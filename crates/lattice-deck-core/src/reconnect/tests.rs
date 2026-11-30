//! Backoff, and the `Link` FSM as event sequences (10-netcore.md › Link, invariant 14).

use std::time::Duration;

use lattice_transport::{LinkStatus, PathInfo, PathKind};

use super::*;

#[test]
fn waits_double_from_the_first_and_stop_at_the_cap() {
    let mut b = Backoff::default();
    let got: Vec<u128> = (0..8).map(|_| b.next_delay().as_millis()).collect();
    assert_eq!(got, [500, 1000, 2000, 4000, 8000, 8000, 8000, 8000]);
}

#[test]
fn every_wait_stays_within_first_and_max_even_after_many_failures() {
    let mut b = Backoff::default();
    for n in 0..10_000 {
        let d = b.next_delay();
        assert!(
            (RECONNECT_FIRST..=RECONNECT_MAX).contains(&d),
            "case={n} {d:?}"
        );
    }
}

#[test]
fn an_opened_link_resets_the_wait() {
    let mut b = Backoff::default();
    b.next_delay();
    b.next_delay();
    b.reset();
    assert_eq!(b.next_delay(), RECONNECT_FIRST);
}

fn relay(ms: u64) -> PathInfo {
    PathInfo::new(PathKind::Relay, Duration::from_millis(ms))
}

fn status(ms: u64, healthy: bool) -> LinkEvent {
    LinkEvent::Status(LinkStatus::new(relay(ms), healthy))
}

fn wait_ms(ms: u64) -> Option<LinkAction> {
    Some(LinkAction::Wait(Duration::from_millis(ms)))
}

/// A link driven through `events`; each step's action and phase.
fn run(events: &[LinkEvent]) -> (Link, Vec<(Option<LinkAction>, LinkPhase)>) {
    let (mut link, first) = Link::start();
    assert_eq!(first, LinkAction::Dial, "a link starts by dialing");
    let steps = events
        .iter()
        .map(|e| {
            let action = link.on(*e);
            (action, link.phase())
        })
        .collect();
    (link, steps)
}

/// A link that is up on `relay(3)`.
fn up() -> Link {
    let (link, _) = run(&[LinkEvent::Opened(relay(3))]);
    link
}

/// One table row: (case, events before, event, want action, want phase).
type Row = (
    &'static str,
    Vec<LinkEvent>,
    LinkEvent,
    Option<LinkAction>,
    LinkPhase,
);

fn check(rows: Vec<Row>) {
    for (name, before, event, action, phase) in rows {
        let (mut link, _) = run(&before);
        assert_eq!(
            (link.on(event), link.phase()),
            (action, phase),
            "case={name}"
        );
    }
}

#[test]
fn every_transition_of_the_table_while_down() {
    use LinkEvent::*;
    use LinkPhase as P;
    let dial = Some(LinkAction::Dial);
    check(vec![
        (
            "connecting/opened",
            vec![],
            Opened(relay(3)),
            None,
            P::Up(relay(3)),
        ),
        (
            "connecting/dial failed",
            vec![],
            DialFailed,
            wait_ms(500),
            P::Lost,
        ),
        (
            "connecting/network",
            vec![],
            NetworkChanged,
            dial,
            P::Connecting,
        ),
        (
            "lost/wait over",
            vec![DialFailed],
            WaitOver,
            dial,
            P::Connecting,
        ),
        (
            "lost/network",
            vec![DialFailed],
            NetworkChanged,
            dial,
            P::Connecting,
        ),
    ]);
}

#[test]
fn every_transition_of_the_table_while_linked() {
    use LinkEvent::*;
    use LinkPhase as P;
    let up = || vec![Opened(relay(3))];
    let stalled = || vec![Opened(relay(3)), status(3, false)];
    check(vec![
        (
            "up/unhealthy",
            up(),
            status(3, false),
            None,
            P::Stalled(relay(3)),
        ),
        (
            "stalled/healthy",
            stalled(),
            status(9, true),
            None,
            P::Up(relay(9)),
        ),
        ("up/refresh", up(), status(7, true), None, P::Up(relay(7))),
        (
            "stalled/refresh",
            stalled(),
            status(5, false),
            None,
            P::Stalled(relay(5)),
        ),
        ("up/ended", up(), Ended, wait_ms(500), P::Lost),
        ("stalled/ended", stalled(), Ended, wait_ms(500), P::Lost),
    ]);
    check(vec![
        ("up/network", up(), NetworkChanged, None, P::Up(relay(3))),
        (
            "stalled/network",
            stalled(),
            NetworkChanged,
            None,
            P::Stalled(relay(3)),
        ),
    ]);
}

#[test]
fn network_change_resets_the_backoff_and_dials_at_once() {
    use LinkEvent::*;
    let (_, steps) = run(&[DialFailed, WaitOver, DialFailed, NetworkChanged, DialFailed]);
    let got: Vec<Option<LinkAction>> = steps.iter().map(|s| s.0).collect();
    assert_eq!(
        got,
        [
            wait_ms(500),
            Some(LinkAction::Dial),
            wait_ms(1000),
            Some(LinkAction::Dial),
            wait_ms(500)
        ],
        "lost + network change: dial at once, and the next wait is the first again"
    );
    let (_, steps) = run(&[Opened(relay(3)), status(3, false), NetworkChanged, Ended]);
    assert_eq!(
        steps[2],
        (None, LinkPhase::Stalled(relay(3))),
        "stalled: no dial"
    );
    assert_eq!(steps[3].0, wait_ms(500));
}

#[test]
fn a_network_change_while_connecting_redials_at_once() {
    use LinkEvent::*;
    let (_, steps) = run(&[DialFailed, WaitOver, NetworkChanged]);
    assert_eq!(steps[2], (Some(LinkAction::Dial), LinkPhase::Connecting));
}

#[test]
fn a_stall_never_redials_while_the_connection_lives() {
    let mut link = up();
    for i in 0..100 {
        let event = status(3, i % 3 == 0);
        assert_eq!(link.on(event), None, "case={i}");
        assert!(link.polls_status(), "case={i}: still on the connection");
    }
}

#[test]
fn stalled_is_never_down() {
    let mut link = up();
    link.on(status(3, false));
    assert_eq!(link.phase(), LinkPhase::Stalled(relay(3)));
    assert_eq!(
        link.input(),
        InputFate::Send,
        "a stalled link is not down (rule 12)"
    );
    assert!(link.polls_status());
}

#[test]
fn input_while_stalled_is_sent() {
    let mut link = up();
    assert_eq!(link.input(), InputFate::Send, "up");
    link.on(status(3, false));
    assert_eq!(
        link.input(),
        InputFate::Send,
        "stalled: on the connection (FR8)"
    );
}

#[test]
fn input_while_lost_is_refused_never_queued() {
    use LinkEvent::*;
    let (link, _) = Link::start();
    assert_eq!(link.input(), InputFate::Offline, "connecting");
    let mut link = up();
    link.on(Ended);
    assert_eq!(link.input(), InputFate::Offline, "lost");
    link.on(WaitOver);
    assert_eq!(link.input(), InputFate::Offline, "connecting again");
    link.on(Opened(relay(3)));
    assert_eq!(link.input(), InputFate::Send, "up again");
}

#[test]
fn a_lost_link_waits_the_backoff_then_dials() {
    use LinkEvent::*;
    let (_, steps) = run(&[
        DialFailed,
        WaitOver,
        DialFailed,
        WaitOver,
        DialFailed,
        WaitOver,
        Opened(relay(3)),
        Ended,
    ]);
    let got: Vec<Option<LinkAction>> = steps.iter().map(|s| s.0).collect();
    let dial = Some(LinkAction::Dial);
    assert_eq!(
        got,
        [
            wait_ms(500),
            dial,
            wait_ms(1000),
            dial,
            wait_ms(2000),
            dial,
            None,
            wait_ms(500)
        ],
        "waits double per failed dial; an opened link resets them (rules 8, 10)"
    );
}

#[test]
fn an_ended_connection_stops_status_polling() {
    let mut link = up();
    assert!(link.polls_status(), "up polls");
    link.on(LinkEvent::Ended);
    assert!(
        !link.polls_status(),
        "Err from status_changed: stop polling"
    );
    assert_eq!(
        link.on(status(3, true)),
        None,
        "a late status changes nothing"
    );
    assert_eq!(link.phase(), LinkPhase::Lost);
}

#[test]
fn late_events_change_nothing() {
    use LinkEvent::*;
    // (case, events before, late event): each leaves the phase and asks for nothing.
    let cases: [(&str, Vec<LinkEvent>, LinkEvent); 7] = [
        ("connecting/status", vec![], status(3, true)),
        ("connecting/ended", vec![], Ended),
        ("connecting/wait over", vec![], WaitOver),
        ("up/opened", vec![Opened(relay(3))], Opened(relay(9))),
        ("up/dial failed", vec![Opened(relay(3))], DialFailed),
        ("lost/status", vec![DialFailed], status(3, false)),
        ("lost/dial failed", vec![DialFailed], DialFailed),
    ];
    for (name, before, event) in cases {
        let (mut link, _) = run(&before);
        let phase = link.phase();
        assert_eq!((link.on(event), link.phase()), (None, phase), "case={name}");
    }
}
