use super::*;
use lattice_key::{NodeKey, SecretKeyBytes};

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn at(s: &str) -> HostPort {
    s.parse().unwrap()
}

fn relay(text: &str) -> DeckRelay {
    DeckSettings::parse(text).unwrap().relay().clone()
}

/// specs/10-settings.md, rules 12 and 29a: `[device]` over `[user]` over `none`.
#[test]
fn the_relay_resolves_device_over_user_over_none() {
    let user = "[user]\nlattice.connectivity.relay = \"udp://user.example.com:7400\"\n";
    let both = format!("{user}[device]\nlattice.connectivity.relay = \"none\"\n");
    let want_user = DeckRelay::Relay {
        at: at("user.example.com:7400"),
        id: None,
    };
    assert_eq!(relay(""), DeckRelay::None, "default");
    assert_eq!(relay(user), want_user, "user scope");
    assert_eq!(relay(&both), DeckRelay::None, "device wins");
}

/// Key table and rule 12: `direct` resolves `[device]` over `[user]` over `true`; an
/// invalid value falls to the next scope (rules 7 and 29b).
#[test]
fn direct_resolves_device_over_user_over_true() {
    let direct = |text: &str| DeckSettings::parse(text).unwrap().direct();
    let user = "[user]\nlattice.connectivity.direct = false\n";
    assert!(direct(""), "default");
    assert!(!direct(user), "user scope");
    let both = format!("{user}[device]\nlattice.connectivity.direct = true\n");
    assert!(direct(&both), "device wins");
    let bad = format!("{user}[device]\nlattice.connectivity.direct = \"no\"\n");
    assert!(
        !direct(&bad),
        "an invalid device value falls to the user value"
    );
    let s = DeckSettings::parse(&both).unwrap();
    assert_eq!(s.stored(Scope::User).direct(), Some(false));
    assert_eq!(s.stored(Scope::Device).direct(), Some(true));
    assert_eq!(s.stored(Scope::Device).relay(), None);
}

/// Rule 29b: an invalid value is skipped; the next scope down applies.
#[test]
fn an_invalid_relay_value_falls_to_the_next_scope() {
    let text = "[user]\nlattice.connectivity.relay = \"udp://ok.example.com:7400\"\n\
                [device]\nlattice.connectivity.relay = \"udp://Bad.example.com:7400\"\n";
    let want = DeckRelay::Relay {
        at: at("ok.example.com:7400"),
        id: None,
    };
    assert_eq!(relay(text), want);
    assert_eq!(
        relay("[user.lattice.connectivity]\nrelay = 7\n"),
        DeckRelay::None
    );
    assert_eq!(
        DeckSettings::parse("not = = toml").map_err(|e| e.code()),
        Err("settings.parse")
    );
}

#[test]
fn relay_urls_roundtrip_in_canonical_form() {
    let with_id = format!("udp://{}@[2001:db8::1]:7400", id(1));
    for case in ["none", "udp://relay.example.com:7400", with_id.as_str()] {
        let r: DeckRelay = case.parse().unwrap();
        assert_eq!(r.to_string(), case, "case={case}");
    }
    for case in [
        "None",
        "relay.example.com:7400",
        "udp://abc@r.example.com:7400",
    ] {
        assert!(case.parse::<DeckRelay>().is_err(), "case={case}");
    }
}

/// specs/10-settings.md, Invariant 1 and rule 29: a pin applies only to its relay; an id in
/// the URL wins.
#[test]
fn a_deck_pin_applies_only_to_its_relay() {
    let text = format!(
        "[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n\
         [device.lattice.connectivity.relay_id]\n\"other.example.com:7400\" = \"{}\"\n",
        id(1)
    );
    let s = DeckSettings::parse(&text).unwrap();
    assert_eq!(s.home_id(), None, "a pin for another relay is ignored");
    assert_eq!(
        s.pin(&at("other.example.com:7400")),
        Some(id(1)),
        "a worker relay pin"
    );
    let pinned = add_pin(&text, &at("relay.example.com:7400"), id(2)).unwrap();
    assert_eq!(DeckSettings::parse(&pinned).unwrap().home_id(), Some(id(2)));
    let explicit = format!(
        "[user]\nlattice.connectivity.relay = \"udp://{}@relay.example.com:7400\"\n",
        id(3)
    );
    let explicit = add_pin(&explicit, &at("relay.example.com:7400"), id(2)).unwrap();
    assert_eq!(
        DeckSettings::parse(&explicit).unwrap().home_id(),
        Some(id(3)),
        "URL id wins"
    );
}

/// specs/10-settings.md, Invariant 4: a pin write keeps every other key and comment, never
/// replaces an entry, and never touches a file it cannot parse.
#[test]
fn a_deck_pin_write_keeps_the_other_keys() {
    let text = format!(
        "# mine\n[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n\
         dev.lattice.terminal.font_size = 13\n\n{PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n",
        id(1)
    );
    let out = add_pin(&text, &at("[2001:db8::1]:7400"), id(2)).unwrap();
    assert!(out.starts_with("# mine\n"), "comment kept: {out}");
    assert!(out.contains("font_size = 13"), "other key kept: {out}");
    let s = DeckSettings::parse(&out).unwrap();
    assert_eq!(s.pin(&at("a.example.com:1")), Some(id(1)));
    assert_eq!(s.pin(&at("[2001:db8::1]:7400")), Some(id(2)));
    let again = add_pin(&out, &at("a.example.com:1"), id(3)).unwrap();
    assert_eq!(again, out, "an existing pin is never replaced");
    let fresh = add_pin("", &at("r.example.com:7400"), id(4)).unwrap();
    assert_eq!(
        DeckSettings::parse(&fresh)
            .unwrap()
            .pin(&at("r.example.com:7400")),
        Some(id(4))
    );
    assert_eq!(
        add_pin("x = = 1", &at("r.example.com:7400"), id(4)),
        Err(SettingsError::Parse)
    );
    let inline = format!(
        "[device]\nlattice.connectivity.relay_id = {{ \"a.example.com:1\" = \"{}\" }}\n",
        id(1)
    );
    assert_eq!(
        add_pin(&inline, &at("r.example.com:7400"), id(4)),
        Err(SettingsError::Invalid),
        "an inline table cannot be extended"
    );
}

/// specs/10-settings.md, Invariant 5 and rule 31a: a removal takes only the entry of its
/// `host:port`, keeps every other key, entry and comment, and never touches a file it
/// cannot parse.
#[test]
fn a_deck_pin_removal_keeps_the_other_keys() {
    let text = format!(
        "# mine\n[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n\
         dev.lattice.terminal.font_size = 13\n\n{PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n\
         \"[2001:db8::1]:7400\" = \"{}\"\n",
        id(1),
        id(2)
    );
    let out = remove_pin(&text, &at("[2001:db8::1]:7400")).unwrap();
    assert!(out.starts_with("# mine\n"), "comment kept: {out}");
    assert!(out.contains("font_size = 13"), "other key kept: {out}");
    let s = DeckSettings::parse(&out).unwrap();
    assert_eq!(s.pin(&at("[2001:db8::1]:7400")), None, "removed");
    assert_eq!(
        s.pin(&at("a.example.com:1")),
        Some(id(1)),
        "the other entry kept"
    );
    assert_eq!(s.relay(), DeckSettings::parse(&text).unwrap().relay());
    assert_eq!(
        remove_pin(&out, &at("[2001:db8::1]:7400")).unwrap(),
        out,
        "nothing to remove"
    );
    assert_eq!(
        remove_pin("x = = 1", &at("a.example.com:1")),
        Err(SettingsError::Parse)
    );
    let inline = format!(
        "[device]\nlattice.connectivity.relay_id = {{ \"a.example.com:1\" = \"{}\" }}\n",
        id(1)
    );
    assert_eq!(
        remove_pin(&inline, &at("a.example.com:1")),
        Err(SettingsError::Invalid),
        "an inline table is left to the user"
    );
}
