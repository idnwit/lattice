use super::*;

/// Key table and rule 12: `direct` resolves `[device]` over `[user]` over `true`; an
/// invalid value falls to the next scope (rule 7).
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
}

/// D66, specs/features/settings.md, rules 29a and 31b: the deck has no relay setting. Old `relay`
/// and `relay_id` keys read as nothing and change no value.
#[test]
fn old_relay_keys_are_ignored() {
    let id = "ab".repeat(32);
    let text = format!(
        "[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n\
         lattice.connectivity.direct = false\n\
         [device.lattice.connectivity.relay_id]\n\"a.example.com:1\" = \"{id}\"\n\
         [device]\nlattice.connectivity.relay = \"udp://Bad.example.com:7400\"\n"
    );
    let s = DeckSettings::parse(&text).unwrap();
    assert!(!s.direct(), "the other keys still read");
    assert_eq!(
        s,
        DeckSettings::parse("[user]\nlattice.connectivity.direct = false\n").unwrap()
    );
}

#[test]
fn a_file_that_is_not_toml_is_a_parse_error() {
    assert_eq!(
        DeckSettings::parse("not = = toml").map_err(|e| e.code()),
        Err("settings.parse")
    );
}
