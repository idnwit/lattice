//! Screen flags, the clipboard query, and wrapped scrollback rows.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use lattice_terminal_common::{
    ClipboardTextRequest, ClipboardTextResult, RunnerLogic, ScrollbackBeforeRequest,
    ScrollbackResult, TerminalState, WireTermError, decode_terminal_state,
};

fn runner() -> RunnerLogic {
    let mut runner = RunnerLogic::new().expect("logic");
    runner.init(b"").expect("init");
    runner.set_shell(1, 1);
    runner
}

fn output(runner: &mut RunnerLogic, bytes: &[u8]) {
    runner.output(1, 1, bytes).expect("output");
}

fn state(runner: &RunnerLogic) -> TerminalState {
    decode_terminal_state(&runner.state_bytes()).expect("valid state")
}

#[test]
fn state_publishes_wrapped_rows_alternate_screen_and_clipboard_seq() {
    let mut runner = runner();
    let start = state(&runner);
    assert_eq!(start.wrap_widths(), [0; 24]);
    assert_eq!(
        (start.alternate_screen(), start.clipboard_seq()),
        (false, 0)
    );
    output(&mut runner, "x".repeat(81).as_bytes());
    assert!(state(&runner).wrap_width(0) > 0, "case=wrapped");
    output(&mut runner, b"\x1b]52;c;aGk=\x07");
    assert_eq!(state(&runner).clipboard_seq(), 1, "case=seq-only-change");
    assert!(!runner.state_delta().is_empty(), "case=seq-delta");
    output(&mut runner, b"\x1b[?1049h");
    assert!(state(&runner).alternate_screen(), "case=alternate");
}

#[test]
fn held_publication_keeps_the_flags_of_the_published_screen() {
    let mut runner = runner();
    let held = format!("\x1b[?2026h{}", "x".repeat(81));
    output(&mut runner, held.as_bytes());
    assert_eq!(state(&runner).wrap_widths(), [0; 24]);
}

#[test]
fn clipboard_text_answers_only_the_latest_sequence() {
    let mut runner = runner();
    output(&mut runner, b"\x1b]52;c;aGk=\x07");
    let mut ask = |seq: u64| {
        let request = ClipboardTextRequest { seq }.encode();
        let bytes = runner.query("clipboard_text", &request).expect("answered");
        ClipboardTextResult::decode(&bytes).expect("canonical")
    };
    let bad = ClipboardTextResult::Error(WireTermError::BadRequest);
    assert_eq!(ask(1), ClipboardTextResult::Ok("hi".to_owned()));
    assert_eq!(ask(0), bad);
    assert_eq!(ask(2), bad);
    let bytes = runner.query("clipboard_text", &[]).expect("answered");
    assert_eq!(ClipboardTextResult::decode(&bytes).expect("canonical"), bad);
    assert!(
        !runner.state_bytes().windows(2).any(|w| w == b"hi"),
        "case=text-never-in-state"
    );
}

#[test]
fn scrollback_pages_carry_the_wrapped_flag() {
    let mut runner = runner();
    let line = format!("{}\r\n{}", "y".repeat(81), "z\r\n".repeat(30));
    output(&mut runner, line.as_bytes());
    let next = state(&runner).next_seq();
    let request = ScrollbackBeforeRequest::new(0, next, 64).encode();
    let bytes = runner.query("scrollback_before", &request).expect("page");
    let ScrollbackResult::Ok(page) = ScrollbackResult::decode(&bytes).expect("canonical") else {
        panic!("page expected");
    };
    let flags: Vec<bool> = page
        .rows
        .iter()
        .take(2)
        .map(|row| row.wrap_width > 0)
        .collect();
    assert_eq!(flags, vec![true, false]);
}

#[test]
fn clipboard_codecs_are_canonical() {
    let request = ClipboardTextRequest { seq: 7 };
    let bytes = request.encode();
    assert_eq!(ClipboardTextRequest::decode(&bytes), Ok(request));
    assert!(ClipboardTextRequest::decode(&[bytes.as_slice(), &[0]].concat()).is_err());
    let result = ClipboardTextResult::Ok("x".to_owned());
    assert_eq!(ClipboardTextResult::decode(&result.encode()), Ok(result));
}

/// Bytes written by the four-field runner: an 8 by 2 screen `a`, `b`, title
/// `old`, `press_release`, one scrollback row.
const FOUR_FIELD_STATE: &str = "060e7465726d696e616c5f7374617465040a6d6f7573655f6d6f6465030d\
70726573735f72656c656173650673637265656e07206465762e6c6174746963652e7465726d696e616c2e67726964\
5f73637265656e021408020201016100000001016200000001010100000f7363726f6c6c6261636b5f6d6574610618\
7465726d696e616c5f7363726f6c6c6261636b5f6d657461030565706f6368020000000000000000086e6578745f73\
657102000000000000f03f0a6f6c646573745f736571020000000000000000057469746c6503036f6c64";

fn four_field_state() -> Vec<u8> {
    let digits: Vec<u8> = FOUR_FIELD_STATE
        .chars()
        .map(|digit| u8::try_from(digit.to_digit(16).expect("hex")).expect("nibble"))
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] * 16 + pair[1])
        .collect()
}

/// TS-2, TS-4: an instance pinned to an old package still validates and loads.
#[test]
fn ts_2_a_four_field_state_loads_with_defaults() {
    let bytes = four_field_state();
    let registry = lattice_terminal_common::terminal_registry();
    let node = lattice_sync_state::decode_node(&bytes, &registry).expect("registry accepts");
    assert_eq!(lattice_sync_state::encode_node(&node), bytes);
    let state = decode_terminal_state(&bytes).expect("decodes");
    assert_eq!((state.title(), state.next_seq()), ("old", 1));
    assert_eq!(state.wrap_widths(), [0, 0]);
    assert_eq!(
        (state.alternate_screen(), state.clipboard_seq()),
        (false, 0)
    );
    let mut viewer = lattice_terminal_common::ViewerLogic::new();
    viewer.load(&bytes).expect("viewer loads");
    assert_eq!(viewer.tree().nodes.len(), 1);
    let mut runner = RunnerLogic::new().expect("logic");
    runner.load(&bytes).expect("runner loads");
}

/// TS-1: some of the three screen fields is not a state.
#[test]
fn ts_1_a_partial_set_of_screen_fields_is_rejected() {
    let registry = lattice_terminal_common::terminal_registry();
    let runner = runner();
    let lattice_sync_state::Node::Object(full) = runner.state() else {
        panic!("object expected");
    };
    for dropped in ["alternate_screen", "wrap_widths", "clipboard_seq"] {
        let mut partial = full.clone();
        partial.fields.remove(dropped);
        let bytes = lattice_sync_state::encode_node(&lattice_sync_state::Node::Object(partial));
        assert!(
            lattice_sync_state::decode_node(&bytes, &registry).is_err(),
            "case={dropped}"
        );
    }
}
