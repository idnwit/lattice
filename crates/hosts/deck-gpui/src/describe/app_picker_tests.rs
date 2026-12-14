use lattice_deck_model::{
    AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput, DeckModel, LinkPath, LinkState,
    ShellInput, WorkerConfig, WorkerId,
};
use lattice_sync_state::{Node, ObjectNode};

use super::*;
use crate::describe::glyph::{failed_glyph, waiting_glyph};

const SAMPLE: &str = "dev.lattice.sample";
const PROJECT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn model(entries: Vec<AppPickerEntry>) -> DeckModel {
    let worker = WorkerId::new("b1").expect("worker id");
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(
        worker.clone(),
        "b1",
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        },
    ));
    model.set_picker_entries(entries);
    let tab = object(
        "tab",
        &[
            ("id", Node::string("t1")),
            ("title", Node::string("Tab")),
            ("placements", Node::List(Vec::new())),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("s1")),
            ("project", Node::string(PROJECT)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    model
        .ingest_workspace(
            &worker,
            &object("workspace", &[("sessions", Node::List(vec![session]))]),
        )
        .expect("fixture workspace");
    model
}

fn open(model: &mut DeckModel) -> AppPickerDialogFrame {
    model
        .route_input(ShellInput::Chrome(ChromeInput::OpenAppPicker(
            AppPickerTarget::existing_tab("t1"),
        )))
        .expect("open routes");
    let frame = model.shell_frame();
    let AppPickerFrame::Open(dialog) = frame.app_picker() else {
        panic!("expected open picker");
    };
    dialog.clone()
}

#[test]
fn entries_render_name_id_and_interim_pane_meta() {
    let mut model = model(vec![AppPickerEntry::new(SAMPLE, "Sample")]);
    let dialog = open(&mut model);
    let entries = entries(&dialog);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].app, SAMPLE);
    assert_eq!(entries[0].name, "Sample");
    assert_eq!(entries[0].meta, "dev.lattice.sample · pane");
    assert_eq!(dialog_status(&dialog), None, "case=idle");
}

#[test]
fn empty_picker_has_interim_empty_copy() {
    let mut model = model(Vec::new());
    let dialog = open(&mut model);
    assert!(entries(&dialog).is_empty());
    assert_eq!(EMPTY_TITLE, "No apps available");
    assert_eq!(EMPTY_DETAIL, "This deck has no pane apps to open");
    assert_eq!(dialog_status(&dialog), None);
}

#[test]
fn pending_and_failed_statuses_use_state_glyphs_and_codes() {
    let worker = WorkerId::new("b1").expect("worker id");
    let mut model = model(vec![AppPickerEntry::new(SAMPLE, "Sample")]);
    let _ = open(&mut model);
    model
        .route_input(ShellInput::Chrome(ChromeInput::SubmitAppPickerEntry {
            app: SAMPLE.to_owned(),
        }))
        .expect("submit");
    let frame = model.shell_frame();
    let AppPickerFrame::Open(dialog) = frame.app_picker() else {
        panic!("open");
    };
    let pending = dialog_status(dialog).expect("pending status");
    assert_eq!(pending.glyph, waiting_glyph());
    assert_eq!(pending.copy, "opening app…");
    assert!(!pending.failed);

    model.report_app_picker_error(&worker, "app.unknown_app");
    let frame = model.shell_frame();
    let AppPickerFrame::Open(dialog) = frame.app_picker() else {
        panic!("open");
    };
    let failed = dialog_status(dialog).expect("failed status");
    assert_eq!(failed.glyph, failed_glyph());
    assert_eq!(failed.copy, "failed · app.unknown_app");
    assert!(failed.failed);
}
