//! The Status block with relay `none` (specs/02-connectivity.md, rules 25a and 28).

use super::*;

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
