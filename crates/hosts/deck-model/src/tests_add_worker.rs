//! Add-worker surface tests: device-local open/close, pass-through submit
//! and copy, and host-reported outcomes of `docs/specs/ui/09-add-worker.md`.

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

use crate::{
    AddWorkerFrame, ChromeInput, DeckModel, InputRoute, LinkPath, LinkState, ShellInput,
    WorkerConfig, WorkerId,
};

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn workspace() -> Node {
    object(
        "workspace",
        &[(
            "sessions",
            Node::List(vec![object(
                "session",
                &[
                    ("id", Node::string("s1")),
                    ("project", Node::string("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a")),
                    ("title", Node::string("Session")),
                    (
                        "tabs",
                        Node::List(vec![object(
                            "tab",
                            &[
                                ("id", Node::string("t1")),
                                ("title", Node::string("Tab")),
                                (
                                    "placements",
                                    Node::List(vec![object(
                                        "placement",
                                        &[
                                            ("id", Node::string("p1")),
                                            (
                                                "instance",
                                                Node::string("0123456789abcdef0123456789abcdef"),
                                            ),
                                            ("surface", Node::string("main")),
                                        ],
                                    )]),
                                ),
                            ],
                        )]),
                    ),
                ],
            )]),
        )],
    )
}

fn directory() -> Node {
    Node::Map(BTreeMap::new())
}

fn direct() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 18,
    }
}

fn worker_id() -> WorkerId {
    WorkerId::new("worker-a").expect("valid worker id")
}

fn pinned_worker_id() -> WorkerId {
    WorkerId::new("worker-new").expect("valid worker id")
}

fn report_pinned(model: &mut DeckModel) -> WorkerId {
    let worker = pinned_worker_id();
    model.report_add_worker_pinned(worker.clone(), "build-02", "deck-payload-text");
    worker
}

fn worker_model() -> DeckModel {
    let mut model = DeckModel::default();
    let worker = worker_id();
    model.upsert_worker(WorkerConfig::new(worker.clone(), "build-01", direct()));
    model
        .ingest_workspace(&worker, &workspace())
        .expect("workspace fixture is valid");
    model
        .ingest_directory(&worker, &directory())
        .expect("directory fixture is valid");
    model
}

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

fn open(model: &mut DeckModel) {
    model
        .route_input(chrome(ChromeInput::OpenAddWorker))
        .expect("open routes");
}

fn add_worker_frame(model: &DeckModel) -> AddWorkerFrame {
    model.shell_frame().add_worker().clone()
}

/// AW-1 precondition: a deck with no pinned workers can open the surface.
#[test]
fn zero_worker_shell_opens_dialog() {
    let mut model = DeckModel::default();
    assert_eq!(add_worker_frame(&model), AddWorkerFrame::Closed);
    let routed = model
        .route_input(chrome(ChromeInput::OpenAddWorker))
        .expect("open routes without workers");
    assert_eq!(routed, InputRoute::Chrome(ChromeInput::OpenAddWorker));
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending());
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
    // Opening pinned nothing.
    assert!(model.shell_frame().workers().is_empty());
}

/// AW-3: both entries share one open command, so reopening yields the
/// identical idle dialog even after a host-reported error.
#[test]
fn reopen_shares_one_idle_dialog() {
    let mut model = DeckModel::default();
    open(&mut model);
    model.report_add_worker_error("pairing.some_error");
    let errored = add_worker_frame(&model);
    open(&mut model);
    let reopened = add_worker_frame(&model);
    assert_ne!(errored, reopened);
    match reopened {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending());
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
}

/// AW-8: routing a submit marks the dialog pending without closing it,
/// pinning anything, or interpreting the payload bytes.
#[test]
fn submit_routes_through_and_marks_dialog_pending() {
    let mut model = DeckModel::default();
    open(&mut model);
    let submit = ChromeInput::SubmitAddWorkerPayload {
        payload: "not a pairing payload".to_owned(),
    };
    let routed = model
        .route_input(chrome(submit.clone()))
        .expect("submit routes");
    assert_eq!(routed, InputRoute::Chrome(submit));
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(dialog.pending(), "case=submit_sets_pending");
        }
        other => panic!("expected pending dialog, got {other:?}"),
    }
    assert!(model.shell_frame().workers().is_empty());
}

/// At most one add-worker submission is in flight: a second submit while
/// pending is refused and leaves the pending dialog untouched.
#[test]
fn duplicate_submit_while_pending_is_refused() {
    let mut model = DeckModel::default();
    open(&mut model);
    let submit = ChromeInput::SubmitAddWorkerPayload {
        payload: "payload".to_owned(),
    };
    model
        .route_input(chrome(submit.clone()))
        .expect("first submit routes");
    let before = add_worker_frame(&model);
    assert_eq!(
        model.route_input(chrome(submit)),
        Err(crate::DeckInputError::Busy),
        "case=duplicate_submit_while_pending"
    );
    assert_eq!(add_worker_frame(&model), before);
}

/// A host error clears pending and carries the opaque code; a later submit
/// clears the stale error and marks pending again.
#[test]
fn error_clears_pending_and_resubmit_clears_error() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "first".to_owned(),
        }))
        .expect("submit routes");
    model.report_add_worker_error("pair.json");
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), Some("pair.json"));
            assert!(!dialog.pending(), "case=error_clears_pending");
        }
        other => panic!("expected errored dialog, got {other:?}"),
    }
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "second".to_owned(),
        }))
        .expect("resubmit after error routes");
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(dialog.pending(), "case=resubmit_sets_pending");
        }
        other => panic!("expected pending dialog, got {other:?}"),
    }
}

/// A pinned outcome replaces the pending dialog and clears the pending state
/// with the dialog surface.
#[test]
fn pinned_outcome_replaces_pending_dialog() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "payload".to_owned(),
        }))
        .expect("submit routes");
    assert!(matches!(
        add_worker_frame(&model),
        AddWorkerFrame::Dialog(dialog) if dialog.pending()
    ));
    report_pinned(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Result(result) => {
            assert_eq!(result.worker_title(), "build-02");
        }
        other => panic!("expected result surface, got {other:?}"),
    }
}

/// AW-21: closing and reopening while a submission is in flight preserves
/// the waiting state and still refuses a second submit.
#[test]
fn reopen_preserves_in_flight_submission() {
    let mut model = DeckModel::default();
    open(&mut model);
    let submit = ChromeInput::SubmitAddWorkerPayload {
        payload: "first".to_owned(),
    };
    model
        .route_input(chrome(submit.clone()))
        .expect("first submit routes");
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    open(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(dialog.pending(), "case=reopen_keeps_pending");
        }
        other => panic!("expected pending dialog, got {other:?}"),
    }
    assert_eq!(
        model.route_input(chrome(submit)),
        Err(crate::DeckInputError::Busy),
        "case=duplicate_submit_after_reopen"
    );
}

/// Reopening after a visible error clears the error and the cleared in-flight
/// state allows a new submission.
#[test]
fn reopen_after_error_clears_error_and_unblocks_submit() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "first".to_owned(),
        }))
        .expect("first submit routes");
    model.report_add_worker_error("pair.json");
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    open(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending(), "case=error_cleared_in_flight");
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "second".to_owned(),
        }))
        .expect("submit after error routes");
}

/// A late error reported after close and reopen sets the error on the visible
/// dialog and clears the in-flight submission.
#[test]
fn late_error_after_reopen_sets_error_and_clears_in_flight() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "first".to_owned(),
        }))
        .expect("submit routes");
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    open(&mut model);
    model.report_add_worker_error("pair.peer_mismatch");
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), Some("pair.peer_mismatch"));
            assert!(!dialog.pending(), "case=late_error_clears_pending");
        }
        other => panic!("expected dialog, got {other:?}"),
    }
}

/// A late error reported while closed is dropped without mutating the closed
/// surface, and reopening shows an idle dialog because in-flight cleared.
#[test]
fn late_error_while_closed_is_dropped_then_reopens_idle() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "first".to_owned(),
        }))
        .expect("submit routes");
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    model.report_add_worker_error("pair.peer_mismatch");
    assert_eq!(add_worker_frame(&model), AddWorkerFrame::Closed);
    open(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending(), "case=closed_error_clears_in_flight");
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "second".to_owned(),
        }))
        .expect("submit after dropped error routes");
}

/// A pinned report while closed opens the result surface and clears in-flight,
/// so opening from the result yields an idle, submittable dialog.
#[test]
fn late_pinned_while_closed_opens_result_and_clears_in_flight() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "first".to_owned(),
        }))
        .expect("submit routes");
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    report_pinned(&mut model);
    assert!(matches!(
        add_worker_frame(&model),
        AddWorkerFrame::Result(_)
    ));
    open(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending(), "case=pin_clears_in_flight");
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
    model
        .route_input(chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: "second".to_owned(),
        }))
        .expect("submit after pin routes");
}

/// The copy input routes through as a chrome command without mutation.
#[test]
fn copy_routes_through_without_mutation() {
    let mut model = DeckModel::default();
    open(&mut model);
    report_pinned(&mut model);
    let before = model.shell_frame();
    let routed = model
        .route_input(chrome(ChromeInput::CopyAddWorkerDeckPayload))
        .expect("copy routes");
    assert_eq!(
        routed,
        InputRoute::Chrome(ChromeInput::CopyAddWorkerDeckPayload)
    );
    assert_eq!(model.shell_frame(), before);
}

/// A host-reported error keeps the dialog open (AW-8) carrying the opaque
/// code verbatim; a config error class (AW-16) is the same opaque slot.
#[test]
fn host_error_keeps_dialog_open_with_opaque_code() {
    let mut model = DeckModel::default();
    open(&mut model);
    model.report_add_worker_error("pairing.validation_class");
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), Some("pairing.validation_class"));
            assert!(!dialog.pending());
        }
        other => panic!("expected dialog, got {other:?}"),
    }
    model.report_add_worker_error("deck.config_write");
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), Some("deck.config_write"));
            assert!(!dialog.pending());
        }
        other => panic!("expected dialog, got {other:?}"),
    }
    // Nothing pinned.
    assert!(model.shell_frame().workers().is_empty());
}

/// A late error report after the user closed the surface is dropped.
#[test]
fn error_report_after_close_is_dropped() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    model.report_add_worker_error("pairing.validation_class");
    assert_eq!(add_worker_frame(&model), AddWorkerFrame::Closed);
}

/// AW-7: a host-reported pin opens the result surface carrying exactly the
/// host-supplied worker title and deck payload, nothing more.
#[test]
fn pinned_outcome_carries_only_host_data() {
    let mut model = DeckModel::default();
    open(&mut model);
    let worker = report_pinned(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Result(result) => {
            assert_eq!(result.worker(), &worker);
            assert_eq!(result.worker_title(), "build-02");
            assert_eq!(result.deck_payload(), "deck-payload-text");
        }
        other => panic!("expected result surface, got {other:?}"),
    }
    // The setter is presentation only: no model worker appears by itself.
    assert!(model.shell_frame().workers().is_empty());
}

/// AW-7 opens the result surface even when the dialog was closed while the
/// submission was in flight.
#[test]
fn pinned_outcome_reopens_after_dismissed_dialog() {
    let mut model = DeckModel::default();
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    report_pinned(&mut model);
    assert!(matches!(
        add_worker_frame(&model),
        AddWorkerFrame::Result(_)
    ));
}

/// Closing is device-local (FR-9): it touches neither workers nor workspace.
#[test]
fn close_leaves_workers_and_workspace_untouched() {
    let mut model = worker_model();
    open(&mut model);
    report_pinned(&mut model);
    let before = model.shell_frame();
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
    let after = model.shell_frame();
    assert_eq!(after.add_worker(), &AddWorkerFrame::Closed);
    assert_eq!(after.workers(), before.workers());
    assert_eq!(after.workspace(), before.workspace());
    assert_eq!(after.worker_panel(), before.worker_panel());
    assert_eq!(after.tools_panel(), before.tools_panel());
    assert_eq!(after.status_bar(), before.status_bar());
}

/// The add-worker surface never interferes with worker selection or the
/// device-local pane focus.
#[test]
fn surface_does_not_affect_selection_or_focus() {
    let mut model = worker_model();
    let second = WorkerId::new("worker-b").expect("valid worker id");
    model.upsert_worker(WorkerConfig::new(second.clone(), "build-02", direct()));

    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SelectWorker(second.clone())))
        .expect("select routes");
    model
        .route_input(chrome(ChromeInput::FocusPlacement {
            placement_id: "missing".to_owned(),
        }))
        .expect_err("unknown placement is refused");
    // Selection still applied while the dialog is open.
    let frame = model.shell_frame();
    let active: Vec<_> = frame
        .workers()
        .iter()
        .filter(|entry| entry.active())
        .collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id(), &second);
    assert!(matches!(frame.add_worker(), AddWorkerFrame::Dialog(_)));
}

/// Out-of-surface submit/copy commands are refused instead of reaching the
/// host as phantom commands.
#[test]
fn submit_and_copy_require_their_surface() {
    let mut model = DeckModel::default();
    let submit = ChromeInput::SubmitAddWorkerPayload {
        payload: "payload".to_owned(),
    };
    assert_eq!(
        model.route_input(chrome(submit)).unwrap_err(),
        crate::DeckInputError::UnknownChromeTarget,
        "case=submit_while_closed"
    );
    assert_eq!(
        model
            .route_input(chrome(ChromeInput::CopyAddWorkerDeckPayload))
            .unwrap_err(),
        crate::DeckInputError::UnknownChromeTarget,
        "case=copy_while_closed"
    );

    open(&mut model);
    assert_eq!(
        model
            .route_input(chrome(ChromeInput::CopyAddWorkerDeckPayload))
            .unwrap_err(),
        crate::DeckInputError::UnknownChromeTarget,
        "case=copy_while_dialog"
    );
}

/// A late error while the result surface is shown is dropped; a successful
/// report replaces an errored dialog because one submission outcome is
/// reported at a time.
#[test]
fn stale_error_does_not_replace_result_and_pin_replaces_error() {
    let mut model = DeckModel::default();
    open(&mut model);
    report_pinned(&mut model);
    model.report_add_worker_error("pairing.validation_class");
    assert!(
        matches!(add_worker_frame(&model), AddWorkerFrame::Result(_)),
        "case=error_while_result_dropped"
    );

    open(&mut model);
    model.report_add_worker_error("pairing.validation_class");
    report_pinned(&mut model);
    assert!(
        matches!(add_worker_frame(&model), AddWorkerFrame::Result(_)),
        "case=pin_replaces_errored_dialog"
    );
}

/// Opening from the result surface yields the same idle dialog as every
/// other entry path.
#[test]
fn open_from_result_resets_to_idle_dialog() {
    let mut model = DeckModel::default();
    open(&mut model);
    report_pinned(&mut model);
    assert!(matches!(
        add_worker_frame(&model),
        AddWorkerFrame::Result(_)
    ));
    open(&mut model);
    match add_worker_frame(&model) {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.error(), None);
            assert!(!dialog.pending());
        }
        other => panic!("expected idle dialog, got {other:?}"),
    }
}
