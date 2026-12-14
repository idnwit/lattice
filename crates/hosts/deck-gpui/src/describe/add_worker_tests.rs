use lattice_deck_model::{
    AddWorkerFrame, AddWorkerResultFrame, ChromeInput, DeckModel, LinkPath, LinkState, ShellInput,
    WorkerConfig, WorkerId,
};

use super::*;
use crate::describe::glyph::GlyphShape;
use crate::tokens::{color, state};

fn open() -> DeckModel {
    let mut model = DeckModel::default();
    model
        .route_input(ShellInput::Chrome(ChromeInput::OpenAddWorker))
        .expect("open routes");
    model
}

fn dialog(model: &DeckModel) -> AddWorkerDialogFrame {
    match model.shell_frame().add_worker() {
        AddWorkerFrame::Dialog(dialog) => dialog.clone(),
        other => panic!("expected dialog, got {other:?}"),
    }
}

fn submit(model: &mut DeckModel, payload: &str) {
    model
        .route_input(ShellInput::Chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: payload.to_owned(),
        }))
        .expect("submit routes");
}

fn result_frame(model: &DeckModel) -> (AddWorkerResultFrame, Vec<WorkerRailEntry>) {
    let shell = model.shell_frame();
    let result = match shell.add_worker() {
        AddWorkerFrame::Result(result) => result.clone(),
        other => panic!("expected result, got {other:?}"),
    };
    (result, shell.workers().to_vec())
}

fn pinned() -> DeckModel {
    let mut model = open();
    report_pinned(&mut model);
    model
}

fn report_pinned(model: &mut DeckModel) {
    let worker = WorkerId::new("b1").expect("valid worker id");
    model.report_add_worker_pinned(worker, "build-01", "{\"version\":1,\"peer\":\"b1\"}");
}

fn relay() -> LinkPath {
    LinkPath::Relay {
        host: "relay.example".to_owned(),
    }
}

#[test]
fn idle_dialog_has_no_status_row() {
    let model = open();
    assert_eq!(dialog_status(&dialog(&model)), None);
}

#[test]
fn pending_dialog_shows_the_waiting_status() {
    let mut model = open();
    submit(&mut model, "payload");
    let status = dialog_status(&dialog(&model)).expect("pending shows status");
    assert_eq!(status.copy, "pairing with worker…");
    assert!(!status.failed);
    assert_eq!(status.glyph.shape, GlyphShape::Bar);
    assert_eq!(status.glyph.hue, state::WAITING);
}

#[test]
fn validation_error_shows_inline_failure_status_and_token() {
    let mut model = open();
    submit(&mut model, "payload");
    model.report_add_worker_error("pair.json");
    let status = dialog_status(&dialog(&model)).expect("error shows status");
    assert_eq!(status.copy, "failed · pair.json");
    assert!(status.failed);
    assert_eq!(status.glyph.shape, GlyphShape::Square);
    assert_eq!(status.glyph.hue, state::ERROR);
}

#[test]
fn resubmit_after_error_returns_to_waiting_status() {
    let mut model = open();
    submit(&mut model, "first");
    model.report_add_worker_error("pair.json");
    submit(&mut model, "second");
    let status = dialog_status(&dialog(&model)).expect("resubmit shows status");
    assert_eq!(status.copy, "pairing with worker…");
    assert!(!status.failed);
}

#[test]
fn paste_field_border_lets_error_win_over_focus_and_hover() {
    let cases = [
        (false, false, color::LINE_STRONG),
        (false, true, color::ACCENT),
        (true, false, state::ERROR),
        (true, true, state::ERROR),
    ];
    for (has_error, focused, want) in cases {
        assert_eq!(
            paste_field_border(has_error, focused),
            want,
            "case=error:{has_error},focused:{focused}"
        );
    }
    assert_eq!(paste_field_hover_border(), color::FG_DIM);
}

fn assert_result_status(
    link: &LinkState,
    label: &str,
    shape: GlyphShape,
    hue: gpui::Rgba,
    copy: &str,
) {
    let mut model = pinned();
    let worker = WorkerId::new("b1").expect("valid worker id");
    model.upsert_worker(WorkerConfig::new(worker, "build-01", link.clone()));
    let (result, workers) = result_frame(&model);
    let desc = describe_result(&result, &workers);
    assert_eq!(desc.status.label, label, "case={link:?}");
    assert_eq!(desc.status.glyph.shape, shape, "case={link:?}");
    assert_eq!(desc.status.glyph.hue, hue, "case={link:?}");
    assert_eq!(desc.status.copy, copy, "case={link:?}");
}

#[test]
fn result_status_follows_fb_mapping_for_connected_and_waiting_states() {
    assert_result_status(
        &LinkState::Connecting,
        "connecting",
        GlyphShape::Bar,
        color::STATUS_WAIT,
        "paired · build-01 · connecting",
    );
    let direct = LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 18,
    };
    assert_result_status(
        &direct,
        "connected",
        GlyphShape::Dot,
        color::STATUS_LIVE,
        "paired · build-01 · direct · 18ms",
    );
    let relay = LinkState::Connected {
        path: relay(),
        rtt_ms: 64,
    };
    assert_result_status(
        &relay,
        "connected",
        GlyphShape::Ring,
        color::STATUS_LIVE,
        "paired · build-01 · relay · 64ms · via relay.example",
    );
    let stalled = LinkState::Stalled {
        path: LinkPath::Direct,
    };
    assert_result_status(
        &stalled,
        "stalled",
        GlyphShape::Bar,
        color::STATUS_WAIT,
        "paired · build-01 · stalled · direct",
    );
}

#[test]
fn result_status_follows_fb_mapping_for_offline_and_asleep_states() {
    let relay_stalled = LinkState::Stalled { path: relay() };
    assert_result_status(
        &relay_stalled,
        "stalled",
        GlyphShape::Bar,
        color::STATUS_WAIT,
        "paired · build-01 · stalled · relay · via relay.example",
    );
    let offline = LinkState::Offline {
        code: "reliable.unreachable",
    };
    assert_result_status(
        &offline,
        "offline",
        GlyphShape::Square,
        color::STATUS_ALERT,
        "paired · build-01 · reconnecting · reliable.unreachable",
    );
    assert_result_status(
        &LinkState::Asleep,
        "asleep",
        GlyphShape::DimRing,
        state::OFFLINE,
        "paired · build-01 · asleep",
    );
}

#[test]
fn result_without_rail_entry_uses_connecting_presentation() {
    let model = pinned();
    let (result, workers) = result_frame(&model);
    assert!(workers.is_empty());
    let desc = describe_result(&result, &workers);
    assert_eq!(desc.status.label, "connecting");
    assert_eq!(desc.status.glyph.shape, GlyphShape::Bar);
    assert_eq!(desc.status.copy, "paired · build-01 · connecting");
}

#[test]
fn result_carries_host_title_and_payload_verbatim() {
    let mut model = open();
    let worker = WorkerId::new("b1").expect("valid worker id");
    let payload = format!("{{\"version\":1,\"blob\":\"{}\"}}", "x".repeat(200));
    model.report_add_worker_pinned(worker.clone(), "build-01", payload.clone());
    model.upsert_worker(WorkerConfig::new(
        worker,
        "build-01",
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 18,
        },
    ));
    let (result, workers) = result_frame(&model);
    let desc = describe_result(&result, &workers);
    assert!(desc.status.copy.starts_with("paired · build-01 ·"));
    assert_eq!(desc.payload, payload);
}
