use super::*;
use lattice_key::{NodeKey, SecretKeyBytes};

fn node() -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([7; 32])).node_id()
}

fn relay(s: &str) -> DeckRelay {
    s.parse().unwrap()
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn block(home: &HomeTracker, direct: bool, test: &RelayTest, now: Duration) -> StatusBlock {
    status_block(&StatusInput {
        home,
        direct,
        node: node(),
        contact: Some("203.0.113.24:51820".parse().unwrap()),
        test,
        now,
        bind: Bind::Bound,
    })
}

/// One row as a tuple: label, mark, text, tone, suffix.
type Row = (&'static str, Option<Mark>, String, Tone, Option<String>);

/// Every row as a [`Row`].
fn rows(b: &StatusBlock) -> Vec<Row> {
    b.rows()
        .iter()
        .map(|r| {
            let suffix = r.suffix().map(str::to_owned);
            (r.label(), r.mark(), r.text().to_owned(), r.tone(), suffix)
        })
        .collect()
}

fn row(b: &StatusBlock, label: &str) -> (Option<Mark>, String) {
    let r = b.rows().iter().find(|r| r.label() == label);
    let r = r.unwrap_or_else(|| panic!("no row {label}: {:?}", rows(b)));
    (r.mark(), r.text().to_owned())
}

fn registered(now: Duration) -> HomeTracker {
    let mut home = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None);
    home.report(
        now,
        HomeReport::Registered,
        Some(Duration::from_millis(42)),
        true,
    );
    home
}

/// specs/02-connectivity.md, rule 25: a registered home relay.
#[test]
fn a_registered_relay_shows_its_address_rtt_and_keepalive() {
    let home = registered(secs(10));
    let b = block(&home, true, &RelayTest::Idle, secs(14));
    let short = short_id(node());
    let want = [
        ("Home relay", None, "udp://relay.example.com:7400"),
        (
            "Registration",
            Some(Mark::State(Status::Online)),
            "registered",
        ),
        (
            "Public address",
            None,
            &format!("relay.example.com:7400 · {short}"),
        ),
        (
            "Relay RTT",
            Some(Mark::Rtt(RttLevel::Good)),
            "relay rtt · 42ms",
        ),
        ("Last keepalive", None, "4s ago"),
    ];
    let got: Vec<_> = rows(&b)
        .into_iter()
        .map(|(l, m, t, ..)| (l, m, t))
        .collect();
    let want: Vec<_> = want
        .iter()
        .map(|(l, m, t)| (*l, *m, (*t).to_owned()))
        .collect();
    assert_eq!(got, want);
    assert_eq!(b.notice(), None);
    assert_eq!(b.test(), TestButton::Ready);
    assert_eq!(
        short.chars().count(),
        9,
        "4 hex, an ellipsis, 4 hex: {short}"
    );
}

/// Rules 18 and 25: while registering there is no public address and the relay is down.
#[test]
fn registering_shows_no_public_address_and_relay_down() {
    let home = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None);
    let b = block(&home, true, &RelayTest::Idle, secs(1));
    assert_eq!(
        row(&b, "Registration"),
        (Some(Mark::State(Status::Idle)), "registering".to_owned())
    );
    assert_eq!(row(&b, "Public address").1, "— (not registered)");
    assert_eq!(
        row(&b, "Relay RTT"),
        (Some(Mark::Rtt(RttLevel::Down)), "relay · down".to_owned())
    );
    assert_eq!(row(&b, "Last keepalive").1, "—");
}

/// Rules 20a, 25 and 25b: a live change registers at once and names the old relay until the
/// new one registers.
#[test]
fn a_live_change_shows_from_and_a_notice_until_registered() {
    let mut home = registered(secs(1));
    home.relay_changed(secs(5), relay("udp://relay-eu.example.com:7400"), None);
    let b = block(&home, true, &RelayTest::Idle, secs(6));
    assert_eq!(row(&b, "Home relay").1, "udp://relay-eu.example.com:7400");
    assert_eq!(
        row(&b, "Registration").1,
        "registering · from relay.example.com:7400"
    );
    let notice = b.notice().expect("a live change notice");
    assert_eq!(notice.status(), Status::Waiting);
    assert_eq!(
        notice.text(),
        "Relay changed, applied live. Links through relay.example.com:7400 stall briefly, \
         then redial."
    );
    home.report(secs(7), HomeReport::Registered, None, true);
    let b = block(&home, true, &RelayTest::Idle, secs(7));
    assert_eq!(row(&b, "Registration").1, "registered");
    assert_eq!(b.notice(), None, "gone once registered");
    home.relay_changed(secs(8), relay("udp://relay-eu.example.com:7400"), None);
    assert!(home.registered(), "the same value changes nothing");
}

/// Rule 20a: a new relay text at the same endpoint with the same id is no change: `udp://A`
/// pinned to X becomes `udp://X@A`. The registration and its samples stay; the Home relay
/// row shows the new text.
#[test]
fn the_same_endpoint_and_id_is_no_live_change() {
    let pin = NodeKey::from_secret(SecretKeyBytes::new([9; 32])).node_id();
    let mut home = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), Some(pin));
    home.report(
        secs(1),
        HomeReport::Registered,
        Some(Duration::from_millis(42)),
        true,
    );
    let url = format!("udp://{pin}@relay.example.com:7400");
    home.relay_changed(secs(5), relay(&url), Some(pin));
    assert!(home.registered(), "case=same endpoint, same id");
    let b = block(&home, true, &RelayTest::Idle, secs(6));
    assert_eq!(row(&b, "Home relay").1, url);
    assert_eq!(row(&b, "Registration").1, "registered");
    assert_eq!(row(&b, "Relay RTT").1, "relay rtt · 42ms");
    assert_eq!(b.notice(), None);

    let other = NodeKey::from_secret(SecretKeyBytes::new([10; 32])).node_id();
    let url = format!("udp://{other}@relay.example.com:7400");
    home.relay_changed(secs(7), relay(&url), Some(other));
    assert!(!home.registered(), "case=same endpoint, another id");
}

/// Rules 25b and 27: no `REG_OK` within 15 s shows `failed · relay.timeout · retrying every
/// 5 s`, with no notice; a lapse starts over.
#[test]
fn no_reg_ok_within_15_s_shows_failed_relay_timeout() {
    let mut home = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None);
    let at = |home: &HomeTracker, now: Duration| {
        row(&block(home, true, &RelayTest::Idle, now), "Registration")
    };
    let just_before = REGISTER_TIMEOUT.saturating_sub(Duration::from_millis(1));
    assert_eq!(at(&home, just_before).1, "registering");
    let failed = (
        Some(Mark::State(Status::Error)),
        "failed · relay.timeout · retrying every 5 s".to_owned(),
    );
    assert_eq!(at(&home, REGISTER_TIMEOUT), failed);
    let b = block(&home, true, &RelayTest::Idle, REGISTER_TIMEOUT);
    assert_eq!(b.notice(), None, "the row says it, not a notice");
    home.report(secs(20), HomeReport::Registered, None, true);
    assert_eq!(at(&home, secs(21)).1, "registered");
    home.report(secs(30), HomeReport::Registering, None, false);
    assert_eq!(at(&home, secs(44)).1, "registering", "a lapse starts over");
    assert_eq!(at(&home, secs(45)), failed);
}

/// Rules 25b and 27: a relay id error shows its code and stops; `relay.id_changed` names
/// the fix.
#[test]
fn a_relay_id_error_shows_its_code_and_the_fix() {
    let mut home = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None);
    home.report(secs(1), HomeReport::Failed("relay.id_changed"), None, false);
    let b = block(&home, true, &RelayTest::Idle, secs(2));
    assert_eq!(
        row(&b, "Registration"),
        (
            Some(Mark::State(Status::Error)),
            "failed · relay.id_changed".to_owned()
        )
    );
    let notice = b.notice().expect("the id_changed notice");
    assert_eq!(notice.status(), Status::Error);
    assert!(notice.text().contains("Re-pin"), "{}", notice.text());
    home.report(secs(1), HomeReport::Failed("relay.no_id"), None, false);
    let b = block(&home, true, &RelayTest::Idle, secs(30));
    assert_eq!(row(&b, "Registration").1, "failed · relay.no_id");
    assert_eq!(b.notice(), None);
}

/// Rule 25a: relay `none` with direct on shows the contact and disables `Test relay`.
#[test]
fn relay_none_shows_direct_only_and_its_contact() {
    let home = HomeTracker::new(secs(0), DeckRelay::None, None);
    let b = block(&home, true, &RelayTest::Idle, secs(1));
    let short = short_id(node());
    let got = rows(&b);
    let want = vec![
        ("Home relay", None, "none".to_owned(), Tone::Normal, None),
        (
            "Registration",
            Some(Mark::State(Status::Offline)),
            "relay none · direct only".to_owned(),
            Tone::Dim,
            None,
        ),
        (
            "Contact",
            None,
            format!("203.0.113.24:51820 · {short}"),
            Tone::Normal,
            Some("direct".to_owned()),
        ),
        ("Relay RTT", None, "—".to_owned(), Tone::Dim, None),
        ("Last keepalive", None, "—".to_owned(), Tone::Dim, None),
    ];
    assert_eq!(got, want);
    assert_eq!(b.test(), TestButton::NoRelay);
    assert_eq!(b.notice(), None);
}

/// specs/10-settings.md, rule 30a; 02, rule 25a: relay `none` with direct off has no path.
#[test]
fn relay_none_with_direct_off_shows_no_connection() {
    let home = HomeTracker::new(secs(0), DeckRelay::None, None);
    let b = block(&home, false, &RelayTest::Idle, secs(1));
    let reg = b
        .rows()
        .iter()
        .find(|r| r.label() == "Registration")
        .unwrap();
    assert_eq!(reg.text(), "no connection");
    assert_eq!(reg.tone(), Tone::Error);
    assert_eq!(
        reg.mark(),
        Some(Mark::State(Status::Error)),
        "shape and hue"
    );
    assert_eq!(row(&b, "Contact").1, "— none");
    let notice = b.notice().expect("the no path notice");
    assert_eq!(notice.status(), Status::Error);
    assert_eq!(notice.lead(), Some("No path to this deck."));
    assert_eq!(b.test(), TestButton::NoRelay);
}

/// Rule 28 table: with relay `none` the result row shows nothing, even a result from
/// before the change.
#[test]
fn relay_none_shows_no_test_relay_row() {
    let home = HomeTracker::new(secs(0), DeckRelay::None, None);
    let ok = RelayTest::Ok {
        rtt: Duration::from_millis(38),
        at: "10:14:02".to_owned(),
    };
    let failed = RelayTest::Failed {
        code: "link.no_home".to_owned(),
        at: "10:15:40".to_owned(),
    };
    for (name, test) in [("ok", ok), ("failed", failed)] {
        for direct in [true, false] {
            let b = block(&home, direct, &test, secs(1));
            assert!(
                b.rows().iter().all(|r| r.label() != "Test relay"),
                "case={name} direct={direct}: {:?}",
                rows(&b)
            );
            assert_eq!(b.test(), TestButton::NoRelay, "case={name}");
        }
    }
}

/// Rule 28: Test relay states.
#[test]
fn test_relay_runs_then_shows_its_result_until_the_next_test() {
    let home = registered(secs(1));
    let mut test = RelayTest::Idle;
    assert!(test.start());
    assert!(!test.start(), "one test at a time");
    let b = block(&home, true, &test, secs(2));
    assert_eq!(b.test(), TestButton::Running);
    assert!(
        b.rows().iter().all(|r| r.label() != "Test relay"),
        "running: no row"
    );

    test.finish(Ok(Duration::from_millis(38)), "10:14:02".to_owned());
    let b = block(&home, true, &test, secs(3));
    assert_eq!(b.test(), TestButton::Ready);
    let ok = b.rows().iter().find(|r| r.label() == "Test relay").unwrap();
    assert_eq!(ok.mark(), Some(Mark::Rtt(RttLevel::Good)));
    assert_eq!(ok.text(), "relay ok · 38ms");
    assert_eq!(ok.suffix(), Some("at 10:14:02"));

    test.finish(Err("relay.timeout".to_owned()), "10:15:40".to_owned());
    assert!(
        matches!(test, RelayTest::Ok { .. }),
        "no test runs: ignored"
    );
    assert!(test.start());
    test.finish(Err("relay.timeout".to_owned()), "10:15:40".to_owned());
    let b = block(&home, true, &test, secs(4));
    let failed = b.rows().iter().find(|r| r.label() == "Test relay").unwrap();
    assert_eq!(failed.mark(), Some(Mark::State(Status::Error)));
    assert_eq!(failed.text(), "failed · relay.timeout");
    assert_eq!(failed.suffix(), Some("at 10:15:40"));
}

/// 02-connectivity.md › Relay RTT: thresholds 50 ms and 150 ms.
#[test]
fn rtt_levels_follow_the_thresholds() {
    let cases = [
        (49, RttLevel::Good),
        (50, RttLevel::Fair),
        (150, RttLevel::Fair),
        (151, RttLevel::Poor),
    ];
    for (ms, want) in cases {
        assert_eq!(RttLevel::of(Duration::from_millis(ms)), want, "case={ms}ms");
    }
}

/// design-change.md › Design invariants: state is shape + hue. An error text always has the
/// error square.
#[test]
fn an_error_tone_always_has_the_error_square() {
    let mut homes = vec![
        HomeTracker::new(secs(0), DeckRelay::None, None),
        HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None),
        registered(secs(1)),
    ];
    let mut failed = HomeTracker::new(secs(0), relay("udp://relay.example.com:7400"), None);
    failed.report(secs(1), HomeReport::Failed("relay.no_id"), None, false);
    homes.push(failed);
    for home in &homes {
        for direct in [true, false] {
            for now in [secs(1), secs(60)] {
                let b = block(home, direct, &RelayTest::Idle, now);
                for r in b.rows().iter().filter(|r| r.tone() == Tone::Error) {
                    assert_eq!(r.mark(), Some(Mark::State(Status::Error)), "case={r:?}");
                }
            }
        }
    }
}

/// A failed bind (e.g. `deck.key`) shows its code with the error shape and says a restart
/// is needed, with a relay or `none`; Test relay is off until the deck transport is bound.
#[test]
fn a_failed_bind_shows_its_code_and_turns_test_relay_off() {
    let test = RelayTest::Idle;
    for relay_text in ["udp://relay.example.com:7400", "none"] {
        let home = HomeTracker::new(secs(0), relay(relay_text), None);
        let input = |bind| StatusInput {
            home: &home,
            direct: true,
            node: node(),
            contact: None,
            test: &test,
            now: secs(20),
            bind,
        };
        let failed = status_block(&input(Bind::Failed("deck.key")));
        let want = (
            Some(Mark::State(Status::Error)),
            "failed · deck.key · restart needed".to_owned(),
        );
        assert_eq!(row(&failed, "Registration"), want, "case={relay_text}");
        let tone = failed.rows().iter().find(|r| r.label() == "Registration");
        assert_eq!(
            tone.map(StatusRow::tone),
            Some(Tone::Error),
            "case={relay_text}"
        );
        assert_eq!(failed.test(), TestButton::NoNet, "case={relay_text}");
        let binding = status_block(&input(Bind::Binding));
        assert_eq!(binding.test(), TestButton::NoNet, "case={relay_text}");
    }
}
