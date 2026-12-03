use super::*;
use crate::settings::PIN_HEADER;
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use lattice_sync_proto::HostPort;

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn at(s: &str) -> HostPort {
    s.parse().unwrap()
}

fn relay(s: &str) -> Setting {
    Setting::Relay(s.parse().unwrap())
}

fn parse(text: &str) -> DeckSettings {
    DeckSettings::parse(text).unwrap()
}

/// specs/10-settings.md, Invariant 7 and rule 29c: an editor write keeps every other key,
/// table, pin and comment, and never touches a file it cannot parse.
#[test]
fn an_editor_write_keeps_the_other_keys() {
    let text = format!(
        "# mine\n[user]\nlattice.connectivity.relay = \"udp://old.example.com:7400\"\n\
         dev.lattice.terminal.font_size = 13 # keep\n\n[device]\nlattice.connectivity.direct = false\n\n\
         {PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n",
        id(1)
    );
    let out = write_setting(&text, Scope::User, &relay("udp://new.example.com:7400")).unwrap();
    assert!(out.starts_with("# mine\n[user]\n"), "comment kept: {out}");
    assert!(
        out.contains("font_size = 13 # keep"),
        "other key kept: {out}"
    );
    let s = parse(&out);
    assert_eq!(s.relay().to_string(), "udp://new.example.com:7400");
    assert!(!s.direct(), "the device value kept");
    assert_eq!(s.pin(&at("a.example.com:1")), Some(id(1)), "pin kept");
    assert_eq!(
        out.replace("new.example.com", "old.example.com"),
        text,
        "only the one line changed"
    );

    let direct = write_setting(&out, Scope::Device, &Setting::Direct(true)).unwrap();
    let s = parse(&direct);
    assert!(s.direct());
    assert_eq!(s.relay().to_string(), "udp://new.example.com:7400");
    assert_eq!(s.pin(&at("a.example.com:1")), Some(id(1)));

    assert_eq!(
        write_setting("x = = 1", Scope::User, &Setting::Direct(false)),
        Err(SettingsError::Parse),
        "a file that is not TOML is never written"
    );
}

/// Rule 29c: a key held in another form than the deck writes is left to the user.
#[test]
fn a_key_in_another_form_is_never_rewritten() {
    for text in [
        "[user.lattice.connectivity]\nrelay = \"udp://a.example.com:1\"\n",
        "[user]\nlattice = { connectivity = { direct = true } }\n",
        "[user] # mine\n[user.lattice.connectivity]\ndirect = true\n",
    ] {
        for value in [relay("udp://b.example.com:2"), Setting::Direct(false)] {
            assert_eq!(
                write_setting(text, Scope::User, &value),
                Err(SettingsError::Invalid),
                "case={text:?} value={value:?}"
            );
        }
    }
}

/// Rule 6: a write equal to the next scope down removes the key from the scope.
#[test]
fn a_write_equal_to_the_next_scope_down_removes_the_key() {
    let text = "[user]\nlattice.connectivity.relay = \"udp://a.example.com:1\"\n\
                lattice.connectivity.direct = false\n";
    let none = write_setting(text, Scope::User, &relay("none")).unwrap();
    assert_eq!(
        parse(&none).stored(Scope::User).relay(),
        None,
        "the default"
    );
    assert_eq!(none, "[user]\nlattice.connectivity.direct = false\n");

    let same = write_setting(text, Scope::Device, &relay("udp://a.example.com:1")).unwrap();
    assert_eq!(same, text, "equal to User: the device scope holds nothing");
    let other = write_setting(text, Scope::Device, &Setting::Direct(true)).unwrap();
    assert_eq!(parse(&other).stored(Scope::Device).direct(), Some(true));
    let back = write_setting(&other, Scope::Device, &Setting::Direct(false)).unwrap();
    assert_eq!(
        parse(&back).stored(Scope::Device).direct(),
        None,
        "equal to User"
    );
    let on = write_setting("", Scope::User, &Setting::Direct(true)).unwrap();
    assert_eq!(on, "", "the default is never stored");
}

/// Rule 29c: a new key goes under its scope's header; a file without one gains it.
#[test]
fn a_new_key_goes_under_its_scope_header() {
    let fresh = write_setting("", Scope::Device, &relay("udp://r.example.com:7400")).unwrap();
    assert_eq!(
        fresh,
        "[device]\nlattice.connectivity.relay = \"udp://r.example.com:7400\"\n"
    );
    let text = format!(
        "[device]\n\n{PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n",
        id(1)
    );
    let out = write_setting(&text, Scope::Device, &Setting::Direct(false)).unwrap();
    assert!(
        out.starts_with("[device]\nlattice.connectivity.direct = false\n"),
        "{out}"
    );
    assert_eq!(parse(&out).pin(&at("a.example.com:1")), Some(id(1)));
}

/// Rule 30a: relay `none` with `direct` off is allowed, and the write is stored.
#[test]
fn relay_none_with_direct_off_is_stored() {
    let text = "[user]\nlattice.connectivity.relay = \"udp://a.example.com:1\"\n";
    let off = write_setting(text, Scope::User, &Setting::Direct(false)).unwrap();
    let both = write_setting(&off, Scope::User, &relay("none")).unwrap();
    let s = parse(&both);
    assert_eq!(*s.relay(), DeckRelay::None);
    assert!(!s.direct());
    assert_eq!(s.stored(Scope::User).direct(), Some(false), "stored");
}
