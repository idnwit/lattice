//! The rendered add-worker dialog states, countdown, and notice
//! (`docs/specs/ui/09-add-worker.md`), driven on the test clock.

use std::time::Duration;

use super::*;

/// Opens the dialog, types `payload`, and connects to `build-server`, which
/// has `left` of its time.
fn connecting(payload: &str, left: Duration) -> Harness {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.cx.simulate_input(payload);
    harness.cx.simulate_keystrokes("enter");
    let deadline = harness.cx.executor().now() + left;
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_connecting("build-server");
        model.report_add_worker_deadline(deadline);
    });
    harness.sync();
    harness
}

fn advance(harness: &mut Harness, by: Duration) {
    harness.cx.executor().advance_clock(by);
    harness.cx.run_until_parked();
}

fn counting(harness: &mut Harness) -> bool {
    let view = harness.view.clone();
    harness
        .cx
        .update(|_, app| view.read(app).countdown_running())
}

fn report_error(harness: &mut Harness, code: &'static str) {
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_add_worker_error(code)
    });
    harness.sync();
}

#[test]
fn the_opened_dialog_shows_the_command_the_field_and_no_status() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    for selector in [
        "chrome:add-worker-command",
        "chrome:add-worker-copy",
        "chrome:add-worker-field",
        "chrome:add-worker-submit",
        "chrome:add-worker-close",
    ] {
        assert!(harness.rendered(selector), "case={selector}");
    }
    assert!(!harness.rendered("chrome:add-worker-pending"));
    assert!(!harness.rendered("chrome:add-worker-error"));
    assert!(!counting(&mut harness), "case=idle_has_no_timer");
}

#[test]
fn connect_is_disabled_until_there_is_pair_info() {
    let mut harness = Harness::new(ready());
    harness.click("chrome:add-worker-open");
    harness.drain();
    harness.click("chrome:add-worker-submit");
    harness.cx.simulate_keystrokes("enter");
    assert!(harness.drain().is_empty());
}

#[test]
fn aw_10_the_countdown_ticks_every_second() {
    let mut harness = connecting("payload", Duration::from_secs(52));
    assert!(harness.rendered("chrome:add-worker-pending:connecting · 52 s left"));
    assert!(harness.rendered("chrome:add-worker-pending-glyph"));
    assert!(harness.rendered("chrome:add-worker-field-disabled"));
    advance(&mut harness, Duration::from_secs(1));
    assert!(harness.rendered("chrome:add-worker-pending:connecting · 51 s left"));
    advance(&mut harness, Duration::from_secs(1));
    assert!(harness.rendered("chrome:add-worker-pending:connecting · 50 s left"));
}

#[test]
fn aw_19_the_disabled_field_takes_no_edits_and_no_second_submit() {
    let mut harness = connecting("payload", Duration::from_secs(60));
    harness.drain();
    harness.cx.simulate_input("x");
    harness.cx.simulate_keystrokes("enter backspace enter");
    harness.click("chrome:add-worker-submit");
    assert!(harness.drain().is_empty());
}

#[test]
fn the_countdown_stops_when_the_attempt_ends_or_the_dialog_closes() {
    let mut harness = connecting("payload", Duration::from_secs(60));
    assert!(counting(&mut harness), "case=connecting");
    report_error(&mut harness, "pair.timeout");
    assert!(!counting(&mut harness), "case=failed");

    let mut harness = connecting("payload", Duration::from_secs(60));
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAddWorker))
    );
    assert!(!counting(&mut harness), "case=closed");
}

#[test]
fn aw_16_a_failure_keeps_the_text_and_connect_tries_again() {
    let mut harness = connecting("payload", Duration::from_secs(60));
    report_error(&mut harness, "pair.timeout");
    assert!(harness.rendered("chrome:add-worker-error"));
    assert!(harness.rendered("chrome:add-worker-error-glyph"));
    assert!(harness.rendered("chrome:add-worker-field"));
    harness.drain();
    harness.click("chrome:add-worker-submit");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned()
        })]
    );
    assert!(harness.rendered("chrome:add-worker-pending"));
}

#[test]
fn aw_13_the_paired_notice_leaves_by_itself() {
    let mut harness = Harness::new(ready());
    let view = harness.view.clone();
    view.update(&mut harness.cx, |view, cx| {
        view.show_paired_notice("build-server", cx);
    });
    harness.cx.run_until_parked();
    assert!(harness.rendered("chrome:paired-notice"));
    advance(&mut harness, Duration::from_secs(2));
    assert!(!harness.rendered("chrome:paired-notice"));
}
