use super::*;

fn settings(direct: bool) -> DeckSettings {
    let text = format!("[user]\nlattice.connectivity.direct = {direct}\n");
    DeckSettings::parse(&text).unwrap()
}

/// A core bound with `direct` on.
fn bound() -> ConnCore {
    let mut core = ConnCore::new(settings(true));
    assert_eq!(core.bound(true), [], "bound as read");
    core
}

/// A changed `direct` applies live; an old `relay` key moves nothing (D66).
#[test]
fn reload_applies_what_changed() {
    let mut core = bound();
    let direct = core.written(Key::Direct, Ok(settings(false)));
    assert_eq!(direct, [Effect::SetDirect(false)]);
    let same = core.written(Key::Direct, Ok(settings(false)));
    assert_eq!(same, [], "case=same value");
    let old = DeckSettings::parse(
        "[user]\nlattice.connectivity.direct = false\nlattice.connectivity.relay = \"udp://a.example.com:1\"\n",
    )
    .unwrap();
    assert_eq!(core.written(Key::Direct, Ok(old)), [], "case=old relay key");
}

/// Rule 25: a refused write shows under its own row and changes nothing; a stored one
/// clears it; the scope switch clears all.
#[test]
fn errors_stay_with_their_rows() {
    let mut core = bound();
    let failed = core.written(Key::Direct, Err(FieldError::Write));
    assert_eq!(failed, []);
    assert_eq!(core.errors().direct, Some(FieldError::Write));
    core.written(Key::Direct, Ok(settings(true)));
    assert_eq!(core.errors().direct, None);
    core.written(Key::Direct, Err(FieldError::Parse));
    core.on_cmd(ConnCmd::ClearErrors);
    assert_eq!(core.errors(), RowErrors::default());
}

/// Commands write the settings they name; `↺` writes the next scope down.
#[test]
fn commands_become_writes() {
    let mut core = bound();
    assert_eq!(
        core.on_cmd(ConnCmd::Direct(Scope::User, false)),
        [Effect::Write(Scope::User, Setting::Direct(false))]
    );
    assert_eq!(
        core.on_cmd(ConnCmd::Reset(Scope::User, Key::Direct)),
        [Effect::Write(Scope::User, Setting::Direct(true))]
    );
}

/// Edits made while the transport binds apply once it is bound.
#[test]
fn edits_while_binding_apply_once_bound() {
    let mut core = ConnCore::new(settings(true));
    let while_binding = core.written(Key::Direct, Ok(settings(false)));
    assert_eq!(while_binding, [], "nothing to call yet");
    assert_eq!(core.bound(true), [Effect::SetDirect(false)]);
}

/// A failed bind applies nothing.
#[test]
fn a_failed_bind_applies_nothing() {
    let mut core = ConnCore::new(settings(true));
    core.bind_failed("deck.key".to_owned());
    assert_eq!(core.net(), &NetState::Failed("deck.key".to_owned()));
    assert_eq!(core.written(Key::Direct, Ok(settings(false))), []);
}
