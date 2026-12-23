//! The add-worker attempt on the deck host (AW-7 to AW-17): what the dialog,
//! the rail, and the bindings show before and after the pin is paired.

use std::time::Instant;

use lattice_node::{PinState, PinStates};

use super::*;

/// One dialog on a zero-pin deck that adds the worker of `payload`.
struct Adding {
    dir: tempfile::TempDir,
    host: Entity<DeckHost<MemoryConn>>,
    cx: VisualTestContext,
    peer: NodeId,
    payload: String,
    live_pins: Receiver<LivePinCall>,
    cancelled: Receiver<NodeId>,
}

impl Adding {
    fn new(seed: u8, uplinks: impl FnOnce(NodeId) -> Vec<Uplink<MemoryConn>>) -> Self {
        Self::with_states(seed, uplinks, None)
    }

    fn with_states(
        seed: u8,
        uplinks: impl FnOnce(NodeId) -> Vec<Uplink<MemoryConn>>,
        states: Option<watch::Receiver<PinStates>>,
    ) -> Self {
        let (dir, config, local) = zero_pin_deck_dir();
        let (peer, payload, _) = worker_payload(seed, "build-02", 9000);
        let (mut io, live_pins, _shutdowns) =
            TestIo::persistent(local, dir.path(), config, uplinks(peer));
        let (cancel_log, cancelled) = sync_channel(DIAL_LOG_LEN);
        io.cancelled = Some(cancel_log);
        io.pin_states = states;
        let (host, mut cx) = open(test_host(io, Vec::new(), None));
        open_dialog(&host, &mut cx);
        Self {
            dir,
            host,
            cx,
            peer,
            payload,
            live_pins,
            cancelled,
        }
    }

    fn submit(&mut self) -> ShellFrame {
        let (delivery, frame) = submit_payload(&self.host, &mut self.cx, &self.payload);
        assert_eq!(delivery, Delivery::Accepted, "case=accepted");
        self.cx.run_until_parked();
        frame
    }

    fn apply(&mut self, state: PinState) -> ShellFrame {
        let states = PinStates::from([(self.peer, state)]);
        self.host
            .update(&mut self.cx, |host, cx| host.set_pin_states(&states, cx));
        shown(&self.host, &mut self.cx)
    }

    fn bound(&self) -> bool {
        let worker = worker_of(self.peer);
        self.host
            .read_with(&self.cx, |host, _| host.has_worker(&worker))
    }
}

fn phase(frame: &ShellFrame) -> Option<AddWorkerPhase> {
    match frame.add_worker() {
        AddWorkerFrame::Closed => None,
        AddWorkerFrame::Dialog(dialog) => Some(dialog.phase().clone()),
    }
}

fn connecting(deadline: Option<Instant>) -> Option<AddWorkerPhase> {
    Some(AddWorkerPhase::Connecting {
        worker_title: "build-02".to_owned(),
        deadline,
    })
}

/// A dialled memory worker that records its first dial.
fn dialled(peer: NodeId, log: SyncSender<()>) -> Uplink<MemoryConn> {
    let (deck_conn, worker_side) = conn_pair(peer_of_deck(), peer).expect("memory pair");
    // Held open for the whole test.
    std::mem::forget(worker_side);
    signaled_uplink(peer, RpcConn::new(deck_conn), log)
}

fn peer_of_deck() -> NodeId {
    peer(1)
}

#[test]
fn aw_14_a_worker_enters_the_rail_only_on_success() {
    let (dialed_tx, dialed) = sync_channel(DIAL_LOG_LEN);
    let mut adding = Adding::new(31, |peer| vec![dialled(peer, dialed_tx)]);
    let frame = adding.submit();
    assert_eq!(phase(&frame), connecting(None), "case=connecting");
    assert!(dialed.try_recv().is_ok(), "case=dialled_at_once");
    assert_eq!(
        adding.live_pins.try_recv().map(|call| call.peer),
        Ok(adding.peer),
        "case=live_pin"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let frame = adding.apply(PinState::Pending { deadline });
    assert_eq!(phase(&frame), connecting(Some(deadline)), "case=deadline");
    assert!(frame.workers().is_empty(), "case=rail_before_success");
    assert!(!adding.bound(), "case=unbound_before_success");
    let saved = load_config(adding.dir.path()).expect("saved config");
    assert!(saved.peers().is_empty(), "case=nothing_written");

    let frame = adding.apply(PinState::Paired);
    let worker = worker_of(adding.peer);
    assert_eq!(phase(&frame), None, "case=dialog_closed");
    assert_eq!(frame.workers().len(), 1, "case=rail");
    assert!(frame.workers()[0].active(), "case=selected");
    assert_eq!(frame.workers()[0].title(), "build-02", "case=title");
    assert!(
        adding
            .host
            .read_with(&adding.cx, |host, _| host.is_worker_bound(&worker)),
        "case=bound_on_the_held_connection"
    );
    assert!(
        adding.cx.debug_bounds("chrome:paired-notice").is_some(),
        "case=notice"
    );
}

#[test]
fn success_selects_the_new_worker_over_an_older_one() {
    let (dir, config, local) = zero_pin_deck_dir();
    let (new, payload, _) = worker_payload(35, "build-02", 9000);
    let old = peer(36);
    let uplinks = vec![pending_uplink(old), pending_uplink(new)];
    let (io, _live_pins, _shutdowns) = TestIo::persistent(local, dir.path(), config, uplinks);
    let (host, mut cx) = open(test_host(io, vec![pinned(old, "old")], None));
    open_dialog(&host, &mut cx);
    submit_payload(&host, &mut cx, &payload);
    let states = PinStates::from([(new, PinState::Paired)]);
    host.update(&mut cx, |host, cx| host.set_pin_states(&states, cx));
    let frame = shown(&host, &mut cx);
    let active: Vec<_> = frame.workers().iter().filter(|w| w.active()).collect();
    assert_eq!(active.len(), 1, "case=one_active");
    assert_eq!(active[0].id(), &worker_of(new), "case=new_selected");
}

#[test]
fn aw_16_a_timeout_or_write_failure_keeps_the_dialog_and_retry_works() {
    let code = "config.io";
    for (case, outcome, want) in [
        ("timeout", PinState::Expired { kept: false }, "pair.timeout"),
        ("write", PinState::Failed { code, kept: false }, code),
    ] {
        let mut adding = Adding::new(62, |peer| vec![pending_uplink(peer), pending_uplink(peer)]);
        adding.submit();
        let frame = adding.apply(outcome);
        assert_eq!(dialog_error(&frame), Some(want), "case={case}");
        assert!(frame.workers().is_empty(), "case={case}");
        assert!(!adding.bound(), "case={case}");
        let frame = adding.submit();
        assert_eq!(phase(&frame), connecting(None), "case={case}-retry");
        let frame = adding.apply(PinState::Paired);
        assert_eq!(frame.workers().len(), 1, "case={case}-retry-paired");
    }
}

#[test]
fn aw_19_a_second_submit_while_connecting_is_refused() {
    let mut adding = Adding::new(44, |peer| vec![pending_uplink(peer)]);
    adding.submit();
    let (delivery, _) = submit_payload(&adding.host, &mut adding.cx, &adding.payload);
    assert_eq!(delivery, Delivery::Refused);
    assert!(adding.live_pins.try_recv().is_ok(), "case=first");
    assert!(adding.live_pins.try_recv().is_err(), "case=no_second_pin");
}

#[test]
fn aw_12_closing_cancels_the_attempt_and_reopens_idle() {
    let mut adding = Adding::new(45, |peer| vec![pending_uplink(peer)]);
    adding.submit();
    let (_, frame) = send(
        &adding.host,
        &mut adding.cx,
        chrome(ChromeInput::CloseAddWorker),
    );
    assert_eq!(phase(&frame), None, "case=closed");
    assert_eq!(adding.cancelled.try_recv(), Ok(adding.peer), "case=cancel");
    // A late report of the dropped attempt changes nothing.
    let frame = adding.apply(PinState::Paired);
    assert!(frame.workers().is_empty(), "case=forgotten");
    let frame = open_dialog(&adding.host, &mut adding.cx);
    assert_eq!(phase(&frame), Some(AddWorkerPhase::Idle), "case=reopen");
}

#[test]
fn a_close_that_loses_to_the_saved_pin_lists_the_worker() {
    let (states, watched) = watch::channel(PinStates::new());
    let mut adding = Adding::with_states(46, |peer| vec![pending_uplink(peer)], Some(watched));
    adding.submit();
    // Saved on the node, not yet seen by the deck.
    states.send_if_modified(|all| {
        all.insert(adding.peer, PinState::Paired);
        false
    });
    send(
        &adding.host,
        &mut adding.cx,
        chrome(ChromeInput::CloseAddWorker),
    );
    let frame = shown(&adding.host, &mut adding.cx);
    assert_eq!(phase(&frame), None, "case=closed");
    assert_eq!(frame.workers().len(), 1, "case=listed");
}

#[test]
fn aw_15_pairing_a_known_worker_again_changes_nothing_until_it_succeeds() {
    let (dialed_tx, dialed) = sync_channel(DIAL_LOG_LEN);
    let mut adding = Adding::new(33, |peer| vec![dialled(peer, dialed_tx)]);
    adding.submit();
    adding.apply(PinState::Paired);
    assert!(dialed.try_recv().is_ok(), "case=first_dial");
    let (_, renamed, _) = worker_payload(33, "new-name", 9021);
    adding.payload = renamed;

    for (case, outcome) in [
        ("expired", PinState::Expired { kept: true }),
        (
            "write",
            PinState::Failed {
                code: "config.io",
                kept: true,
            },
        ),
    ] {
        open_dialog(&adding.host, &mut adding.cx);
        adding.submit();
        let frame = adding.apply(outcome);
        assert!(dialog_error(&frame).is_some(), "case={case}");
        assert_eq!(frame.workers()[0].title(), "build-02", "case={case}");
        assert!(adding.bound(), "case={case}");
    }
    adding.submit();
    let frame = adding.apply(PinState::Paired);
    assert_eq!(frame.workers().len(), 1, "case=one_entry");
    assert_eq!(frame.workers()[0].title(), "new-name", "case=renamed");
    assert_eq!(phase(&frame), None, "case=closed");
    assert!(dialed.try_recv().is_err(), "case=no_second_dial");
}

#[test]
fn invalid_pair_info_reports_its_code_and_writes_nothing() {
    let mut adding = Adding::new(47, |_| Vec::new());
    let config = adding.dir.path().join(lattice_pairing::CONFIG_FILE);
    let before = std::fs::read(&config).expect("config");
    let no_addresses = format!(
        "{{\"version\":1,\"peer_id\":\"{}\",\"addresses\":[]}}",
        peer(41).to_hex()
    );
    for (payload, code) in [
        ("not a pairing payload", "pair.json"),
        (no_addresses.as_str(), "pair.no_addresses"),
    ] {
        adding.payload = payload.to_owned();
        let frame = adding.submit();
        assert_eq!(dialog_error(&frame), Some(code), "case={code}");
        assert!(frame.workers().is_empty(), "case={code}");
    }
    assert_eq!(std::fs::read(&config).expect("config"), before);
    assert!(adding.live_pins.try_recv().is_err(), "case=no_live_pin");
}
