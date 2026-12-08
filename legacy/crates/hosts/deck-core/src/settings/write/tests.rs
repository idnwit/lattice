use super::*;
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};

/// The table of the removed pin map (rule 31b): an old file may still hold it, and an editor
/// write keeps it like any other table.
const PIN_HEADER: &str = "[device.lattice.connectivity.relay_id]";

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn parse(text: &str) -> DeckSettings {
    DeckSettings::parse(text).unwrap()
}

/// specs/features/settings.md, Invariant 7: an editor write keeps every other key, table, old
/// relay key and comment, and never touches a file it cannot parse.
#[test]
fn an_editor_write_keeps_the_other_keys() {
    let text = format!(
        "# mine\n[user]\nlattice.connectivity.relay = \"udp://old.example.com:7400\"\n\
         dev.lattice.terminal.font_size = 13 # keep\n\n[device]\n\n\
         {PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n",
        id(1)
    );
    let out = write_setting(&text, Scope::User, &Setting::Direct(false)).unwrap();
    assert!(out.starts_with("# mine\n[user]\n"), "comment kept: {out}");
    assert!(
        out.contains("font_size = 13 # keep"),
        "other key kept: {out}"
    );
    assert!(
        out.contains("relay = \"udp://old.example.com:7400\""),
        "old key kept: {out}"
    );
    assert!(!parse(&out).direct());
    assert!(
        out.contains(&format!("\"a.example.com:1\" = \"{}\"", id(1))),
        "map kept: {out}"
    );

    assert_eq!(
        write_setting("x = = 1", Scope::User, &Setting::Direct(false)),
        Err(SettingsError::Parse),
        "a file that is not TOML is never written"
    );
}

/// A key held in another form than the deck writes is left to the user.
#[test]
fn a_key_in_another_form_is_never_rewritten() {
    for text in [
        "[user]\nlattice = { connectivity = { direct = true } }\n",
        "[user] # mine\n[user.lattice.connectivity]\ndirect = true\n",
    ] {
        assert_eq!(
            write_setting(text, Scope::User, &Setting::Direct(false)),
            Err(SettingsError::Invalid),
            "case={text:?}"
        );
    }
}

/// Rule 6: a write equal to the next scope down removes the key from the scope.
#[test]
fn a_write_equal_to_the_next_scope_down_removes_the_key() {
    let text = "[user]\nlattice.connectivity.direct = false\n";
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
    let off = write_setting("", Scope::User, &Setting::Direct(false)).unwrap();
    assert_eq!(off, "[user]\nlattice.connectivity.direct = false\n");
}

/// A new key goes under its scope's header; a file without one gains it.
#[test]
fn a_new_key_goes_under_its_scope_header() {
    let fresh = write_setting("", Scope::Device, &Setting::Direct(false)).unwrap();
    assert_eq!(fresh, "[device]\nlattice.connectivity.direct = false\n");
    let text = format!(
        "[device]\n\n{PIN_HEADER}\n\"a.example.com:1\" = \"{}\"\n",
        id(1)
    );
    let out = write_setting(&text, Scope::Device, &Setting::Direct(false)).unwrap();
    assert!(
        out.starts_with("[device]\nlattice.connectivity.direct = false\n"),
        "{out}"
    );
    assert!(out.contains(PIN_HEADER), "map kept: {out}");
}
