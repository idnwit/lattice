use lattice_deck_model::{
    ChromeInput, DeckModel, LinkPath, LinkState, ProjectCreateFields, ProjectCreateFrame,
    ShellInput, WorkerConfig, WorkerId,
};

use super::*;
use crate::describe::glyph::GlyphShape;
use crate::tokens::{color, state};

fn worker_id() -> WorkerId {
    WorkerId::new("b1").expect("worker id")
}

fn open() -> DeckModel {
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(
        worker_id(),
        "build-01",
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 18,
        },
    ));
    model
        .route_input(ShellInput::Chrome(ChromeInput::OpenProjectCreate))
        .expect("open routes");
    model
}

fn dialog(model: &DeckModel) -> lattice_deck_model::ProjectCreateDialogFrame {
    match model.shell_frame().project_create() {
        ProjectCreateFrame::Dialog(dialog) => dialog.clone(),
        other => panic!("expected project dialog, got {other:?}"),
    }
}

fn submit(model: &mut DeckModel) {
    let fields = ProjectCreateFields::try_new("Apollo", "/work/apollo").expect("fields");
    model
        .route_input(ShellInput::Chrome(ChromeInput::SubmitProjectCreate(fields)))
        .expect("submit routes");
}

#[test]
fn dialog_lead_names_the_worker_and_labels_its_two_fields() {
    let model = open();
    assert_eq!(dialog(&model).worker_title(), "build-01");
    assert_eq!(lead_copy("build-01"), "Create a project on build-01");
    assert_eq!(NAME_LABEL, "Name");
    assert_eq!(FOLDER_LABEL, "Folder on worker");
    assert_eq!(SUBMIT_LABEL, "Create");
    assert_eq!(TITLE, "Create project");
    assert_eq!(NAME_PLACEHOLDER, "project name");
    assert_eq!(FOLDER_PLACEHOLDER, "/path/on/worker");
}

#[test]
fn idle_dialog_has_no_status_row() {
    let model = open();
    assert_eq!(dialog_status(&dialog(&model)), None);
}

#[test]
fn pending_dialog_shows_waiting_status() {
    let mut model = open();
    submit(&mut model);
    let status = dialog_status(&dialog(&model)).expect("pending status");
    assert_eq!(status.copy, "creating project…");
    assert!(!status.failed);
    assert_eq!(status.glyph.shape, GlyphShape::Bar);
    assert_eq!(status.glyph.hue, state::WAITING);
}

#[test]
fn rejected_dialog_shows_inline_failure_and_error_token() {
    let mut model = open();
    submit(&mut model);
    model.report_project_create_error(&worker_id(), "project.duplicate_name");
    let status = dialog_status(&dialog(&model)).expect("error status");
    assert_eq!(status.copy, "failed · project.duplicate_name");
    assert!(status.failed);
    assert_eq!(status.glyph.shape, GlyphShape::Square);
    assert_eq!(status.glyph.hue, state::ERROR);
    // Field border helpers keep error above focus and hover.
    assert_eq!(
        crate::describe::add_worker::paste_field_border(true, true),
        state::ERROR
    );
    assert_eq!(
        crate::describe::add_worker::paste_field_hover_border(),
        color::FG_DIM
    );
}

#[test]
fn resubmit_after_error_returns_to_waiting_status() {
    let mut model = open();
    submit(&mut model);
    model.report_project_create_error(&worker_id(), "project.invalid_folder");
    submit(&mut model);
    let status = dialog_status(&dialog(&model)).expect("waiting status");
    assert_eq!(status.copy, "creating project…");
    assert!(!status.failed);
}

#[test]
fn bounds_status_shows_the_local_bounds_failure() {
    let status = bounds_status();
    assert_eq!(status.copy, "failed · project.bounds_exceeded");
    assert!(status.failed);
    assert_eq!(status.glyph.shape, GlyphShape::Square);
    assert_eq!(status.glyph.hue, state::ERROR);
    assert_eq!(BOUNDS_REASON, "fields over bounds");
}
