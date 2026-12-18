//! Public API contract coverage for the terminal common crate.

use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_terminal_common::{
    DEFAULT_COLS, DEFAULT_ROWS, GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, KeyAction,
    MAX_META_INTEGER, MAX_TITLE_BYTES, MOUSE_MODES, RunnerEffect, RunnerLogic,
    SCROLLBACK_META_TYPE_NAME, ScrollbackBeforeRequest, TERMINAL_TYPE_NAME, TermError,
    TermKeyRequest, TermMouseRequest, TermPasteRequest, TermResizeRequest, TerminalState,
    ViewerLogic, decode_terminal_state, encode_scrollback_error, encode_scrollback_ok,
    encode_terminal_state, terminal_registry,
};

#[test]
fn constants_match_contract() {
    assert_eq!(DEFAULT_COLS, 80);
    assert_eq!(DEFAULT_ROWS, 24);
    assert_eq!(GRID_SCREEN_TYPE_NAME, "dev.lattice.terminal.grid_screen");
    assert_eq!(GRID_SCREEN_VERSION, 2);
    assert_eq!(TERMINAL_TYPE_NAME, "terminal_state");
    assert_eq!(SCROLLBACK_META_TYPE_NAME, "terminal_scrollback_meta");
    assert_eq!(MAX_TITLE_BYTES, 1024);
    assert_eq!(MAX_META_INTEGER, 9_007_199_254_740_991);
    assert_eq!(MOUSE_MODES.len(), 5);
    let _ = terminal_registry();
}

#[test]
fn state_and_rpc_public_api() {
    let mut runner = RunnerLogic::new().expect("logic");
    runner.init(b"").expect("init");
    let bytes =
        encode_terminal_state(&decode_terminal_state(&runner.state_bytes()).expect("state"));
    let state: TerminalState = decode_terminal_state(&bytes).expect("state");
    let node = state.to_node();
    assert_eq!(lattice_sync_state::encode_node(&node), bytes);
    assert_eq!(state.title(), "");
    assert_eq!(state.mouse_mode(), "none");
    assert_eq!(state.epoch(), 0);
    assert_eq!(state.oldest_seq(), 0);
    assert_eq!(state.next_seq(), 0);
    assert_eq!(state.snapshot().size().cols(), 80);

    let key = TermKeyRequest::new(KeyName::Enter, KeyAction::Press, true, false, false, false);
    assert_eq!(key.action(), KeyAction::Press);
    assert_eq!(key.modifiers(), (true, false, false, false));
    assert_eq!(TermKeyRequest::decode(&key.encode()).expect("key"), key);
    let paste = TermPasteRequest::new("x".to_owned());
    assert_eq!(paste.text(), "x");
    let mouse = TermMouseRequest::new(
        MouseAction::Wheel,
        MouseButton::WheelUp,
        2,
        3,
        true,
        true,
        false,
        false,
    );
    assert_eq!(mouse.action(), MouseAction::Wheel);
    assert_eq!(mouse.button(), MouseButton::WheelUp);
    assert_eq!((mouse.col(), mouse.row()), (2, 3));
    assert_eq!(mouse.modifiers(), (true, true, false, false));
    assert_eq!(
        TermMouseRequest::decode(&mouse.encode()).expect("mouse"),
        mouse
    );
    let resize = TermResizeRequest::new(90, 20);
    assert_eq!((resize.cols(), resize.rows()), (90, 20));
    assert_eq!(
        TermResizeRequest::decode(&resize.encode()).expect("resize"),
        resize
    );
    let query = ScrollbackBeforeRequest::new(1, 2, 3);
    assert_eq!(
        (query.epoch(), query.before_seq(), query.limit()),
        (1, 2, 3)
    );
    assert_eq!(
        ScrollbackBeforeRequest::decode(&query.encode()).expect("query"),
        query
    );
    assert!(!encode_scrollback_ok(&[], false).is_empty());
    assert!(!encode_scrollback_error(TermError::BadEpoch).is_empty());
}

#[test]
fn viewer_and_runner_public_api() {
    let mut runner = RunnerLogic::default();
    let effects = runner.init(b"").expect("init");
    assert_eq!(effects, vec![RunnerEffect::Spawn { cols: 80, rows: 24 }]);
    runner.set_shell(1, 1);
    runner.output(1, 1, b"x").expect("output");
    let mut viewer = ViewerLogic::new();
    viewer.load(&runner.state_bytes()).expect("load");
    assert_eq!(viewer.tree().vocabulary_version, 1);
}
