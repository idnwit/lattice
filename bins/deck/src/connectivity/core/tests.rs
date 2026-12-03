use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::RelayError;

use super::*;

const RELAY: &str = "udp://relay.example.com:7400";
const OTHER: &str = "udp://other.example.com:7400";

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn settings(relay: &str, direct: bool) -> DeckSettings {
    let text = format!(
        "[user]\nlattice.connectivity.relay = \"{relay}\"\nlattice.connectivity.direct = {direct}\n"
    );
    DeckSettings::parse(&text).unwrap()
}

fn pinned(relay: &str, pin: NodeId) -> DeckSettings {
    let at = relay.trim_start_matches("udp://");
    let text = format!(
        "[user]\nlattice.connectivity.relay = \"{relay}\"\n\
         [device.lattice.connectivity.relay_id]\n\"{at}\" = \"{pin}\"\n"
    );
    DeckSettings::parse(&text).unwrap()
}

fn host(relay: &str) -> HostPort {
    match relay.parse::<DeckRelay>().unwrap() {
        DeckRelay::Relay { at, .. } => at,
        DeckRelay::None => panic!("no relay in {relay}"),
    }
}

fn addr(last: u8) -> SocketAddr {
    SocketAddr::from(([192, 0, 2, last], 7400))
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn status(at: SocketAddr, relay_id: Option<NodeId>, registration: Registration) -> RelayStatus {
    RelayStatus::home(at, relay_id, registration)
}

fn registered() -> Registration {
    Registration::Registered {
        observed: "203.0.113.24:51820".parse().unwrap(),
    }
}

/// A core bound at `relay` (resolved to `addr(1)`), direct on.
fn bound(relay: &str) -> ConnCore {
    let mut core = ConnCore::new(settings(relay, true), Some(id(7)), secs(0));
    let effects = core.bound(
        Bound {
            relay: relay.parse().unwrap(),
            direct: true,
            resolved: (relay != "none").then(|| addr(1)),
            contact: None,
        },
        secs(0),
    );
    assert_eq!(effects, [], "bound as read");
    core
}

fn row(core: &ConnCore, now: Duration, label: &str) -> String {
    let block = core.block(now).unwrap();
    let row = block.rows().iter().find(|r| r.label() == label);
    row.map(|r| r.text().to_owned()).unwrap_or_default()
}

/// Rule 25 (Per peer, Registration): each registration maps to its report; a stopped one
/// keeps its code; no answer yet is no keepalive.
#[test]
fn home_statuses_map_to_tracker_reports() {
    let cases = [
        (Registration::Registering, HomeReport::Registering),
        (registered(), HomeReport::Registered),
        (
            Registration::Failed(RelayError::IdChanged),
            HomeReport::Failed("relay.id_changed"),
        ),
    ];
    for (registration, want) in cases {
        let got = home_report(&status(addr(1), None, registration), None);
        assert_eq!(got, (want, None, false), "case={registration:?}");
    }
}

/// Rule 28: the result stamp is `HH:MM:SS`.
#[test]
fn the_result_stamp_is_the_time_of_day() {
    let cases = [
        (0, "00:00:00"),
        (37_442, "10:24:02"),
        (86_399 + 86_400 * 3, "23:59:59"),
    ];
    for (secs, want) in cases {
        assert_eq!(clock(Duration::from_secs(secs)), want, "case={secs}");
    }
}

/// Rule 29a: a new relay applies live; the same relay or a pin alone moves nothing; a
/// direct change sets direct.
#[test]
fn reload_applies_what_changed() {
    let mut core = bound(RELAY);
    let moved = core.written(Key::Relay, Ok(settings(OTHER, true)), secs(1));
    assert_eq!(moved, [Effect::SetRelay(settings(OTHER, true))]);
    let from = "registering · from relay.example.com:7400";
    assert_eq!(row(&core, secs(1), "Registration"), from);
    let same = core.written(Key::Relay, Ok(settings(OTHER, true)), secs(2));
    assert_eq!(same, [], "case=same relay");
    let pin = core.written(Key::Relay, Ok(pinned(OTHER, id(3))), secs(3));
    assert_eq!(pin, [], "case=pin alone");
    let direct = core.written(Key::Direct, Ok(settings(OTHER, false)), secs(4));
    assert_eq!(direct, [Effect::SetDirect(false)]);
}

/// Rule 25: a refused input or write shows under its own row and changes nothing; a
/// stored one clears it; the scope switch clears all.
#[test]
fn errors_stay_with_their_rows() {
    let mut core = bound(RELAY);
    assert_eq!(core.on_cmd(ConnCmd::Relay(Scope::User, "X".to_owned())), []);
    let failed = core.written(Key::Direct, Err(FieldError::Write), secs(1));
    assert_eq!(failed, []);
    let want = RowErrors {
        relay: Some(FieldError::PatternMismatch),
        relay_id: None,
        direct: Some(FieldError::Write),
    };
    assert_eq!(core.errors(), want);
    core.written(Key::Relay, Ok(settings(RELAY, true)), secs(2));
    assert_eq!(core.errors().relay, None);
    assert_eq!(core.errors().direct, Some(FieldError::Write));
    core.on_cmd(ConnCmd::ClearErrors);
    assert_eq!(core.errors(), RowErrors::default());
}

/// The registration of an address the link left behind is dropped; the current one counts.
#[test]
fn a_status_of_another_address_is_dropped() {
    let mut core = bound(RELAY);
    core.on_home(Some(status(addr(9), None, registered())), secs(1));
    assert_eq!(row(&core, secs(1), "Registration"), "registering");
    core.on_home(Some(status(addr(1), None, registered())), secs(2));
    assert_eq!(row(&core, secs(2), "Registration"), "registered");
}

/// While the new relay resolves, the link still reports the old one: its statuses are
/// dropped, so the new relay shows registering until the link registers there.
#[test]
fn the_old_relay_counts_for_nothing_while_the_new_one_resolves() {
    let mut core = bound(RELAY);
    core.written(Key::Relay, Ok(settings(OTHER, true)), secs(1));
    core.on_home(Some(status(addr(1), None, registered())), secs(2));
    let from = "registering · from relay.example.com:7400";
    assert_eq!(row(&core, secs(2), "Registration"), from);
}

/// Rule 31: the first `REG_OK` of an unpinned relay asks for its pin once; a pinned relay
/// or a URL with an id asks for none.
#[test]
fn the_first_reg_ok_pins_once() {
    let mut core = bound(RELAY);
    let first = core.on_home(Some(status(addr(1), Some(id(3)), registered())), secs(1));
    assert_eq!(first, [Effect::AddPin(host(RELAY), id(3))]);
    let again = core.on_home(Some(status(addr(1), Some(id(3)), registered())), secs(2));
    assert_eq!(again, [], "asked once, not on every PONG");
    core.pinned(Ok(pinned(RELAY, id(3))));
    assert_eq!(core.settings().pin(&host(RELAY)), Some(id(3)));

    let with_id = format!("udp://{}@relay.example.com:7400", id(3));
    let mut core = bound(&with_id);
    let none = core.on_home(Some(status(addr(1), Some(id(3)), registered())), secs(1));
    assert_eq!(none, [], "case=URL with an id");
}

/// Rule 31: Re-pin removes the pin, then the relay registers again, unpinned; a failure
/// shows under Relay id; with no pin there is nothing to do.
#[test]
fn repin_removes_the_pin_and_registers_again() {
    let mut core = ConnCore::new(pinned(RELAY, id(3)), Some(id(7)), secs(0));
    let bound_at = Bound {
        relay: RELAY.parse().unwrap(),
        direct: true,
        resolved: Some(addr(1)),
        contact: None,
    };
    assert_eq!(core.bound(bound_at, secs(0)), []);
    assert_eq!(
        core.on_cmd(ConnCmd::Repin),
        [Effect::RemovePin(host(RELAY))]
    );
    assert_eq!(core.unpinned(Err(FieldError::Write), secs(1)), []);
    assert_eq!(core.errors().relay_id, Some(FieldError::Write));
    let again = core.unpinned(Ok(settings(RELAY, true)), secs(2));
    assert_eq!(again, [Effect::SetRelay(settings(RELAY, true))]);
    assert_eq!(core.errors().relay_id, None);
    assert_eq!(core.on_cmd(ConnCmd::Repin), [], "case=no pin");
    core.relay_set(Ok(Some(addr(1))), None, secs(2));
    let pin = core.on_home(Some(status(addr(1), Some(id(4)), registered())), secs(3));
    assert_eq!(
        pin,
        [Effect::AddPin(host(RELAY), id(4))],
        "the next contact pins"
    );
}

/// Edits made while the transport binds apply once it is bound.
#[test]
fn edits_while_binding_apply_once_bound() {
    let mut core = ConnCore::new(settings(RELAY, true), Some(id(7)), secs(0));
    let while_binding = core.written(Key::Relay, Ok(settings("none", false)), secs(1));
    assert_eq!(while_binding, [], "nothing to call yet");
    let at_bind = Bound {
        relay: RELAY.parse().unwrap(),
        direct: true,
        resolved: Some(addr(1)),
        contact: None,
    };
    let effects = core.bound(at_bind, secs(2));
    let want = [
        Effect::SetRelay(settings("none", false)),
        Effect::SetDirect(false),
    ];
    assert_eq!(effects, want);
}

/// A relay that did not resolve shows `relay.unresolved` and is tried again every
/// `RESOLVE_RETRY`, until it resolves or the relay changes.
#[test]
fn an_unresolved_relay_is_retried() {
    let mut core = ConnCore::new(settings(RELAY, true), Some(id(7)), secs(0));
    let at_bind = Bound {
        relay: RELAY.parse().unwrap(),
        direct: true,
        resolved: None,
        contact: None,
    };
    assert_eq!(core.bound(at_bind, secs(1)), []);
    assert_eq!(
        row(&core, secs(1), "Registration"),
        "failed · relay.unresolved"
    );
    assert_eq!(core.tick(secs(1) + RESOLVE_RETRY / 2), [], "not yet");
    let retry = core.tick(secs(1) + RESOLVE_RETRY);
    assert_eq!(retry, [Effect::SetRelay(settings(RELAY, true))]);
    assert_eq!(
        core.tick(secs(1) + RESOLVE_RETRY),
        [],
        "one retry at a time"
    );
    core.relay_set(Err(RELAY_UNRESOLVED), None, secs(7));
    assert_eq!(core.tick(secs(7) + RESOLVE_RETRY).len(), 1, "tried again");
    core.relay_set(Ok(Some(addr(1))), None, secs(13));
    assert_eq!(core.tick(secs(60)), [], "resolved");
}

/// A failed bind: the code shows, Test relay is off, edits are only stored.
#[test]
fn a_failed_bind_applies_nothing() {
    let mut core = ConnCore::new(settings(RELAY, true), Some(id(7)), secs(0));
    core.bind_failed("deck.key".to_owned());
    assert_eq!(core.on_cmd(ConnCmd::Test), []);
    let edit = core.written(Key::Relay, Ok(settings(OTHER, true)), secs(1));
    assert_eq!(edit, []);
    let shown = row(&core, secs(30), "Registration");
    assert_eq!(shown, "failed · deck.key · restart needed");
}

/// Rule 28: one test at a time, only with a relay and a transport.
#[test]
fn test_relay_runs_one_at_a_time() {
    let mut none = bound("none");
    assert_eq!(none.on_cmd(ConnCmd::Test), [], "case=relay none");
    let mut core = bound(RELAY);
    assert_eq!(core.on_cmd(ConnCmd::Test), [Effect::Test]);
    assert_eq!(core.on_cmd(ConnCmd::Test), [], "case=running");
    core.tested(Ok(Duration::from_millis(38)), "10:14:02".to_owned());
    assert_eq!(row(&core, secs(1), "Test relay"), "relay ok · 38ms");
    assert_eq!(core.on_cmd(ConnCmd::Test), [Effect::Test], "case=done");
}
