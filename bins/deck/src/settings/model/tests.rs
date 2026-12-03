use std::time::Duration;

use super::*;
use lattice_deck_core::{Bind, HomeReport, HomeTracker, RelayTest, StatusInput, status_block};
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use lattice_transport::{PathInfo, PathKind};

fn node(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn parse(text: &str) -> DeckSettings {
    DeckSettings::parse(text).unwrap()
}

const USER_RELAY: &str = "[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n";

/// specs/10-settings.md, rules 21 and 24: no stored key shows the defaults, unmodified.
#[test]
fn an_empty_file_shows_the_defaults_unmodified() {
    let rows = rows_of(&parse(""), EditScope::User, RowErrors::default());
    let want = ConnectivityRows {
        scope: "User".to_owned(),
        relay: "none".to_owned(),
        relay_modified: None,
        relay_error: None,
        relay_id: None,
        relay_id_error: None,
        direct: true,
        direct_modified: None,
        direct_error: None,
    };
    assert_eq!(rows, want);
}

/// Rule 21: `User` shows the user value, `This deck` the device value over it; rule 24: a
/// row is modified only where the selected scope holds the key.
#[test]
fn each_scope_shows_its_values_and_marks_the_keys_it_holds() {
    let text = format!("{USER_RELAY}[device]\nlattice.connectivity.direct = false\n");
    let s = parse(&text);
    let user = rows_of(&s, EditScope::User, RowErrors::default());
    assert_eq!(
        (user.relay.as_str(), user.relay_modified.as_deref()),
        ("udp://relay.example.com:7400", Some("none")),
        "user holds relay"
    );
    assert_eq!((user.direct, user.direct_modified), (true, None));
    let device = rows_of(&s, EditScope::Device, RowErrors::default());
    assert_eq!(device.scope, "This deck");
    assert_eq!(
        (device.relay.as_str(), device.relay_modified),
        ("udp://relay.example.com:7400", None),
        "the user value shows through, unmodified"
    );
    assert_eq!(
        (device.direct, device.direct_modified.as_deref()),
        (false, Some("true"))
    );
}

/// Rule 31: the Relay id row shows the pin of the current home relay, short.
#[test]
fn the_relay_id_row_shows_the_pin_of_the_current_relay() {
    let pin = node(9);
    let text = format!(
        "{USER_RELAY}[device.lattice.connectivity.relay_id]\n\"relay.example.com:7400\" = \"{pin}\"\n\"other.example.com:7400\" = \"{}\"\n",
        node(3)
    );
    let rows = rows_of(&parse(&text), EditScope::User, RowErrors::default());
    assert_eq!(rows.relay_id, Some(short_id(pin)));
    let other = "[device.lattice.connectivity.relay_id]\n\"relay.example.com:7400\" = \"";
    let none = rows_of(
        &parse(&format!("{other}{pin}\"\n")),
        EditScope::User,
        RowErrors::default(),
    );
    assert_eq!(none.relay_id, None, "relay none: no current pin");
}

/// Rules 25 and 29: a non-canonical input is `settings.pattern_mismatch`, with its message.
#[test]
fn relay_input_takes_none_and_canonical_urls_only() {
    let ok = |t: &str| relay_input(t).map(|r| r.to_string());
    assert_eq!(ok("none"), Ok("none".to_owned()));
    let url = "udp://relay.example.com:7400";
    assert_eq!(ok(url), Ok(url.to_owned()));
    for bad in [
        "",
        "X",
        "udp://Relay.example.com:7400",
        "relay.example.com:7400",
    ] {
        assert_eq!(
            relay_input(bad),
            Err(FieldError::PatternMismatch),
            "case={bad}"
        );
    }
    let errors = RowErrors {
        relay: Some(FieldError::PatternMismatch),
        ..RowErrors::default()
    };
    let rows = rows_of(&parse(""), EditScope::User, errors);
    assert_eq!(
        rows.relay_error,
        Some((
            text::PATTERN_MISMATCH.to_owned(),
            text::PATTERN_MISMATCH_TEXT.to_owned()
        ))
    );
}

/// Rule 29c: a refused write keeps its `SettingsError` code; a disk error is a write error.
#[test]
fn a_failed_write_maps_to_its_code() {
    use std::io::{Error, ErrorKind};
    let cases = [
        (
            Error::new(ErrorKind::InvalidData, "settings.invalid"),
            "settings.invalid",
        ),
        (
            Error::new(ErrorKind::InvalidData, "settings.parse"),
            "settings.parse",
        ),
        (Error::from(ErrorKind::PermissionDenied), "settings.write"),
    ];
    for (e, code) in cases {
        assert_eq!(FieldError::of_write(&e).shown().0, code, "case={e}");
    }
}

/// Rules 6 and 24: `↺` writes the next scope down: the user value below `This deck`, the
/// default below `User`.
#[test]
fn reset_writes_the_next_scope_down() {
    let s = parse(USER_RELAY);
    let user_relay = s.relay().clone();
    assert_eq!(
        reset(&s, Scope::Device, Key::Relay),
        Setting::Relay(user_relay)
    );
    assert_eq!(
        reset(&s, Scope::User, Key::Relay),
        Setting::Relay(DeckRelay::None)
    );
    let s = parse("[user]\nlattice.connectivity.direct = false\n");
    assert_eq!(
        reset(&s, Scope::Device, Key::Direct),
        Setting::Direct(false)
    );
    assert_eq!(reset(&s, Scope::User, Key::Direct), Setting::Direct(true));
}

fn block(home: &HomeTracker, direct: bool, test: &RelayTest) -> StatusBlock {
    status_block(&StatusInput {
        home,
        direct,
        node: node(7),
        contact: None,
        test,
        now: Duration::from_secs(4),
        bind: Bind::Bound,
    })
}

/// specs/02-connectivity.md, rule 25: every row keeps its label, glyph, text, tone and
/// suffix; the active worker's link is one chip.
#[test]
fn the_status_block_maps_row_by_row_with_the_link_as_a_peer_chip() {
    let relay: DeckRelay = "udp://relay.example.com:7400".parse().unwrap();
    let mut home = HomeTracker::new(Duration::ZERO, relay, None);
    let rtt = Some(Duration::from_millis(42));
    home.report(Duration::ZERO, HomeReport::Registered, rtt, true);
    let test = RelayTest::Ok {
        rtt: Duration::from_millis(38),
        at: "10:14:02".to_owned(),
    };
    let link = LinkState::Up {
        worker: "build-01".to_owned(),
        path: PathInfo::new(PathKind::Direct, Duration::from_millis(18)),
    };
    let view = status_view(&block(&home, true, &test), &link);
    let rows: Vec<_> = view
        .rows
        .iter()
        .map(|r| {
            (
                r.label.as_str(),
                r.mark,
                r.text.as_str(),
                r.tone,
                r.suffix.as_deref(),
            )
        })
        .collect();
    let good = Some(UiMark::Rtt(UiRtt::Good));
    let n = StatusTone::Normal;
    let want = [
        ("Home relay", None, "udp://relay.example.com:7400", n, None),
        (
            "Registration",
            Some(UiMark::State(UiStatus::Online)),
            "registered",
            n,
            None,
        ),
        ("Public address", None, rows[2].2, n, None),
        ("Relay RTT", good, "relay rtt · 42ms", n, None),
        ("Last keepalive", None, "4s ago", n, None),
        (
            "Test relay",
            good,
            "relay ok · 38ms",
            n,
            Some("at 10:14:02"),
        ),
    ];
    assert_eq!(rows, want);
    assert!(rows[2].2.starts_with("relay.example.com:7400 · "));
    let chip = PeerChip {
        status: UiStatus::Online,
        text: "build-01 · direct · 18ms".to_owned(),
    };
    assert_eq!(view.peers, vec![chip]);
    assert_eq!((view.notice, view.test), (None, TestState::Ready));
}

/// Rules 25a and 28; 10-settings.md, rule 30a: relay `none` with direct off is an error row
/// and notice, shape and hue both; no worker means no chip; the button is disabled.
#[test]
fn no_path_maps_to_the_error_notice_and_a_disabled_test() {
    let home = HomeTracker::new(Duration::ZERO, DeckRelay::None, None);
    let view = status_view(&block(&home, false, &RelayTest::Idle), &LinkState::NoWorker);
    let registration = &view.rows[1];
    assert_eq!(
        (registration.mark, registration.tone),
        (Some(UiMark::State(UiStatus::Error)), StatusTone::Error)
    );
    assert_eq!(view.rows[3].tone, StatusTone::Dim, "Relay RTT `—`");
    let notice = view.notice.expect("the no-path notice");
    assert_eq!(notice.status, UiStatus::Error);
    assert_eq!(notice.lead.as_deref(), Some("No path to this deck."));
    assert!(view.peers.is_empty());
    assert_eq!(view.test, TestState::NoRelay);
}

/// Rule 28: a running test disables the button; a stalled link is the waiting chip.
#[test]
fn a_running_test_and_a_stalled_link_map_to_their_states() {
    let relay: DeckRelay = "udp://relay.example.com:7400".parse().unwrap();
    let home = HomeTracker::new(Duration::ZERO, relay, None);
    let link = LinkState::Stalled {
        worker: "build-01".to_owned(),
        path: PathInfo::new(PathKind::Relay, Duration::from_millis(3)),
    };
    let view = status_view(&block(&home, true, &RelayTest::Running), &link);
    assert_eq!(view.test, TestState::Running);
    assert_eq!(view.peers[0].status, UiStatus::Waiting);
    assert_eq!(
        view.rows[3].mark,
        Some(UiMark::Rtt(UiRtt::Down)),
        "unregistered: relay down"
    );
}

#[test]
fn the_scope_switch_maps_to_the_file_scopes() {
    assert_eq!(scope_of(EditScope::User), Scope::User);
    assert_eq!(scope_of(EditScope::Device), Scope::Device);
}

/// A failed bind: the Registration row names its code, and Test relay is off.
#[test]
fn a_failed_bind_turns_test_relay_off() {
    let relay: DeckRelay = "udp://relay.example.com:7400".parse().unwrap();
    let home = HomeTracker::new(Duration::ZERO, relay, None);
    let block = status_block(&StatusInput {
        home: &home,
        direct: true,
        node: node(7),
        contact: None,
        test: &RelayTest::Idle,
        now: Duration::from_secs(20),
        bind: Bind::Failed("deck.key"),
    });
    let view = status_view(&block, &LinkState::NoWorker);
    assert_eq!(view.test, TestState::NoNet);
    let registration = view.rows.iter().find(|r| r.label == "Registration");
    let text = registration.map(|r| (r.text.as_str(), r.tone));
    assert_eq!(
        text,
        Some(("failed · deck.key · restart needed", StatusTone::Error))
    );
}

/// Rule 25: each error shows under its own row.
#[test]
fn each_error_shows_under_its_row() {
    let errors = RowErrors {
        relay: None,
        relay_id: Some(FieldError::Write),
        direct: Some(FieldError::Parse),
    };
    let rows = rows_of(&parse(""), EditScope::User, errors);
    let shown = |code: &str, text: &str| Some((code.to_owned(), text.to_owned()));
    assert_eq!(rows.relay_error, None);
    assert_eq!(rows.relay_id_error, shown(text::WRITE, text::WRITE_TEXT));
    assert_eq!(rows.direct_error, shown(text::PARSE, text::PARSE_TEXT));
}
