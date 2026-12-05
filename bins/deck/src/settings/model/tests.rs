use super::*;

fn parse(text: &str) -> DeckSettings {
    DeckSettings::parse(text).unwrap()
}

/// specs/features/settings.md, rules 21 and 24: no stored key shows the default, unmodified.
#[test]
fn an_empty_file_shows_the_defaults_unmodified() {
    let rows = rows_of(&parse(""), EditScope::User, RowErrors::default());
    let want = ConnectivityRows {
        scope: "User".to_owned(),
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
    let s = parse(
        "[user]\nlattice.connectivity.direct = false\n[device]\nlattice.connectivity.direct = true\n",
    );
    let user = rows_of(&s, EditScope::User, RowErrors::default());
    assert_eq!(
        (user.direct, user.direct_modified.as_deref()),
        (false, Some("true"))
    );
    let device = rows_of(&s, EditScope::Device, RowErrors::default());
    assert_eq!(device.scope, "This deck");
    assert_eq!(
        (device.direct, device.direct_modified.as_deref()),
        (true, Some("true"))
    );
    let shown_through = parse("[user]\nlattice.connectivity.direct = false\n");
    let device = rows_of(&shown_through, EditScope::Device, RowErrors::default());
    assert_eq!(
        (device.direct, device.direct_modified),
        (false, None),
        "the user value shows through, unmodified"
    );
}

/// D66: an old `relay` key in the file shows nowhere and changes no row.
#[test]
fn an_old_relay_key_shows_nowhere() {
    let old = parse("[user]\nlattice.connectivity.relay = \"udp://relay.example.com:7400\"\n");
    assert_eq!(
        rows_of(&old, EditScope::User, RowErrors::default()),
        rows_of(&parse(""), EditScope::User, RowErrors::default())
    );
}

/// A refused write keeps its `SettingsError` code; a disk error is a write error.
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
    let s = parse("[user]\nlattice.connectivity.direct = false\n");
    assert_eq!(
        reset(&s, Scope::Device, Key::Direct),
        Setting::Direct(false)
    );
    assert_eq!(reset(&s, Scope::User, Key::Direct), Setting::Direct(true));
}

#[test]
fn the_scope_switch_maps_to_the_file_scopes() {
    assert_eq!(scope_of(EditScope::User), Scope::User);
    assert_eq!(scope_of(EditScope::Device), Scope::Device);
}

/// Rule 25: each error shows under its own row.
#[test]
fn each_error_shows_under_its_row() {
    let errors = RowErrors {
        direct: Some(FieldError::Parse),
    };
    let rows = rows_of(&parse(""), EditScope::User, errors);
    let shown = Some((text::PARSE.to_owned(), text::PARSE_TEXT.to_owned()));
    assert_eq!(rows.direct_error, shown);
}
