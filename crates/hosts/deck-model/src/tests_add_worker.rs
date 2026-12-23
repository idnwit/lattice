//! Add-worker surface tests: device-local open and close, pass-through
//! submit, and host-reported progress of `docs/specs/ui/09-add-worker.md`.

use std::time::{Duration, Instant};

use crate::{
    AddWorkerFrame, AddWorkerPhase, ChromeInput, DeckInputError, DeckModel, DeckModelError,
    InputRoute, LinkPath, LinkState, ShellInput, WorkerConfig, WorkerId,
};

fn worker(id: &str) -> WorkerId {
    WorkerId::new(id).expect("valid worker id")
}

fn config(id: &str) -> WorkerConfig {
    let link = LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 18,
    };
    WorkerConfig::new(worker(id), id, link)
}

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

fn open(model: &mut DeckModel) {
    model
        .route_input(chrome(ChromeInput::OpenAddWorker))
        .expect("open routes");
}

fn close(model: &mut DeckModel) {
    model
        .route_input(chrome(ChromeInput::CloseAddWorker))
        .expect("close routes");
}

fn submit_input() -> ChromeInput {
    ChromeInput::SubmitAddWorkerPayload {
        payload: "not a pairing payload".to_owned(),
    }
}

fn submit(model: &mut DeckModel) {
    model
        .route_input(chrome(submit_input()))
        .expect("submit routes");
}

fn phase(model: &DeckModel) -> Option<AddWorkerPhase> {
    match model.shell_frame().add_worker() {
        AddWorkerFrame::Closed => None,
        AddWorkerFrame::Dialog(dialog) => Some(dialog.phase().clone()),
    }
}

fn connecting(title: &str, deadline: Option<Instant>) -> Option<AddWorkerPhase> {
    Some(AddWorkerPhase::Connecting {
        worker_title: title.to_owned(),
        deadline,
    })
}

/// AW-1: a deck with no pinned workers opens the idle dialog.
#[test]
fn zero_worker_shell_opens_the_idle_dialog() {
    let mut model = DeckModel::default();
    assert_eq!(phase(&model), None);
    let routed = model
        .route_input(chrome(ChromeInput::OpenAddWorker))
        .expect("open routes without workers");
    assert_eq!(routed, InputRoute::Chrome(ChromeInput::OpenAddWorker));
    assert_eq!(phase(&model), Some(AddWorkerPhase::Idle));
    assert!(model.shell_frame().workers().is_empty());
}

/// AW-19: a submit starts one attempt and a second one is refused.
#[test]
fn a_submit_connects_and_refuses_another() {
    let mut model = DeckModel::default();
    open(&mut model);
    let routed = model
        .route_input(chrome(submit_input()))
        .expect("submit routes");
    assert_eq!(routed, InputRoute::Chrome(submit_input()));
    assert_eq!(phase(&model), connecting("", None));
    assert_eq!(
        model.route_input(chrome(submit_input())),
        Err(DeckInputError::Busy),
        "case=duplicate"
    );
    assert_eq!(phase(&model), connecting("", None), "case=unchanged");
    open(&mut model);
    assert_eq!(phase(&model), connecting("", None), "case=reopen_in_flight");
    assert!(
        model.shell_frame().workers().is_empty(),
        "case=rail_unchanged"
    );
}

/// AW-10: the host names the worker and the deadline of the attempt.
#[test]
fn the_host_reports_the_name_and_the_deadline() {
    let mut model = DeckModel::default();
    open(&mut model);
    submit(&mut model);
    let deadline = Instant::now() + Duration::from_secs(60);
    model.report_add_worker_connecting("build-server");
    model.report_add_worker_deadline(deadline);
    assert_eq!(phase(&model), connecting("build-server", Some(deadline)));
}

/// AW-16: a failure keeps the dialog open and `Connect` works again.
#[test]
fn a_failure_keeps_the_dialog_and_allows_a_retry() {
    let mut model = DeckModel::default();
    open(&mut model);
    submit(&mut model);
    model.report_add_worker_error("pair.timeout");
    assert_eq!(
        phase(&model),
        Some(AddWorkerPhase::Failed {
            code: "pair.timeout"
        })
    );
    submit(&mut model);
    assert_eq!(phase(&model), connecting("", None), "case=retry");
    model.report_add_worker_error("config.io");
    close(&mut model);
    open(&mut model);
    assert_eq!(
        phase(&model),
        Some(AddWorkerPhase::Idle),
        "case=reopen_clears"
    );
}

/// AW-12: closing forgets the attempt, so late reports change nothing.
#[test]
fn closing_forgets_the_attempt() {
    let mut model = DeckModel::default();
    open(&mut model);
    submit(&mut model);
    close(&mut model);
    model.report_add_worker_error("pair.timeout");
    model.report_add_worker_connecting("late");
    model.report_add_worker_deadline(Instant::now());
    assert_eq!(phase(&model), None, "case=late_reports");
    open(&mut model);
    assert_eq!(phase(&model), Some(AddWorkerPhase::Idle), "case=reopen");
    submit(&mut model);
}

/// AW-13: success closes the dialog and selects the new worker.
#[test]
fn success_closes_the_dialog_and_selects_the_worker() {
    let mut model = DeckModel::default();
    model.upsert_worker(config("worker-a"));
    open(&mut model);
    submit(&mut model);
    assert_eq!(
        model.report_add_worker_paired(&worker("worker-new")),
        Err(DeckModelError::UnknownWorker),
        "case=not_in_the_rail"
    );
    model.upsert_worker(config("worker-new"));
    model
        .report_add_worker_paired(&worker("worker-new"))
        .expect("known worker");
    assert_eq!(phase(&model), None, "case=closed");
    assert_eq!(model.active_worker(), Some(&worker("worker-new")));
}

/// A submit outside the dialog never reaches the host.
#[test]
fn a_submit_requires_the_dialog() {
    let mut model = DeckModel::default();
    assert_eq!(
        model.route_input(chrome(submit_input())),
        Err(DeckInputError::UnknownChromeTarget)
    );
}

/// The dialog never interferes with worker selection.
#[test]
fn the_dialog_does_not_block_selection() {
    let mut model = DeckModel::default();
    model.upsert_worker(config("worker-a"));
    model.upsert_worker(config("worker-b"));
    open(&mut model);
    model
        .route_input(chrome(ChromeInput::SelectWorker(worker("worker-b"))))
        .expect("select routes");
    assert_eq!(model.active_worker(), Some(&worker("worker-b")));
    assert_eq!(phase(&model), Some(AddWorkerPhase::Idle));
}
