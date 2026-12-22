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
    assert_eq!(start.wrapped_rows(), "0".repeat(24));
    assert_eq!(
        (start.alternate_screen(), start.clipboard_seq()),
        (false, 0)
    );
    output(&mut runner, "x".repeat(81).as_bytes());
    assert!(state(&runner).wrapped(0), "case=wrapped");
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
    assert_eq!(state(&runner).wrapped_rows(), "0".repeat(24));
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
    let flags: Vec<bool> = page.rows.iter().take(2).map(|row| row.wrapped).collect();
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
