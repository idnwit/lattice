//! The built-in echo app, built to wasm32 and run through the worker's apps runner (D42, D43).
//!
//! Echo answers sends, refuses bad input, runs out of fuel, and its viewer module follows the
//! state and turns a submit into a `send`. The module comes from the package
//! `lattice-builtin-apps` builds and embeds, so this tests what a deck ships to `latticed`.

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod apps {
    use std::sync::Arc;

    use lattice_app::{AppId, AppsAction, BAD_ACTION, InstanceId, Mode, PackageHash};
    use lattice_app_echo::{EchoApiAction, EchoError, EchoParams, EchoState, Message};
    use lattice_builtin_apps::Builtin;
    use lattice_package::Package;
    use lattice_wasm::{Limits, TRAP, WasmApp, engine};
    use lattice_worker::{AppsEffect, AppsRunner, BootEpoch, Installed, StateSync};

    fn builtin(id: &str) -> (&'static Builtin, Package) {
        let b = lattice_builtin_apps::by_id(id).unwrap();
        (b, Package::verify(&b.package(), b.bytes).unwrap())
    }

    fn echo_hash() -> PackageHash {
        builtin(lattice_app_echo::APP_ID).0.package()
    }

    fn echo_id() -> AppId {
        AppId::try_new(lattice_app_echo::APP_ID).unwrap()
    }

    fn runner_with(limits: Limits) -> AppsRunner {
        let (b, package) = builtin(lattice_app_echo::APP_ID);
        let app = WasmApp::load(&engine().unwrap(), &package.runner, Limits::default())
            .unwrap()
            .with_limits(limits);
        let runner = Arc::new(move |params: &[u8], mode: Mode| app.instantiate(params, mode));
        let mut apps = AppsRunner::new(BootEpoch::from_unix_millis(0));
        apps.install(b.package(), Installed::new(package.manifest, runner));
        apps
    }

    fn create(apps: &mut AppsRunner) -> Result<InstanceId, String> {
        let params = lattice_state::encode(&EchoParams::default()).unwrap();
        let action = AppsAction::Create {
            app: echo_id(),
            package: Some(echo_hash()),
            params,
            session: "test".to_owned(),
        };
        apps.on_apps_action(action).1.map(|iid| iid.unwrap())
    }

    fn send(text: &str) -> Vec<u8> {
        lattice_state::encode(&EchoApiAction::Send(Message::new(text))).unwrap()
    }

    #[test]
    fn echo_as_wasm_answers_send_with_its_seq_and_syncs_the_line() {
        let mut apps = runner_with(Limits::default());
        let iid = create(&mut apps).unwrap();

        let (effects, reply) = apps.on_instance_action(iid, &send("hello"));
        assert_eq!(reply, Ok(lattice_state::encode(&1u64).unwrap()));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AppsEffect::Delta { iid: i, .. } if *i == iid)),
            "the committed line goes out as a delta: {effects:?}"
        );

        let Some(StateSync::Full { bytes, .. }) = apps.state_sync(iid, None).0 else {
            panic!("a new reader gets the full state");
        };
        let state: EchoState = lattice_state::decode(&bytes).unwrap();
        let lines: Vec<_> = state
            .lines()
            .iter()
            .map(|l| l.get().text().to_owned())
            .collect();
        assert_eq!(lines, ["hello"]);
    }

    #[test]
    fn a_refused_send_crosses_as_the_app_error_and_commits_nothing() {
        let mut apps = runner_with(Limits::default());
        let iid = create(&mut apps).unwrap();
        let (effects, reply) = apps.on_instance_action(iid, &send("   "));
        let err = reply.unwrap_err();
        assert_eq!(err.code(), "empty");
        let detail: EchoError = lattice_state::decode(err.detail()).unwrap();
        assert!(matches!(detail, EchoError::Empty));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, AppsEffect::Delta { .. }))
        );
    }

    #[test]
    fn bytes_that_are_no_action_are_refused_by_the_guest() {
        let mut apps = runner_with(Limits::default());
        let iid = create(&mut apps).unwrap();
        let (_, reply) = apps.on_instance_action(iid, &[0xff, 0xff]);
        assert_eq!(reply.unwrap_err().code(), BAD_ACTION);
    }

    #[test]
    fn a_runner_out_of_fuel_fails_to_create() {
        let mut apps = runner_with(Limits {
            fuel_per_call: 10,
            ..Limits::default()
        });
        assert_eq!(create(&mut apps), Err(TRAP.to_owned()));
    }

    /// A hand-encoded ABI v0 runner (the same module as `lattice-wasm` `tests/modules.rs`): `lattice_init` gives `Some(Step::default())`,
    /// `lattice_step` gives `Step::default()`, and `lattice_snapshot` hits `unreachable`.
    fn runner_whose_snapshot_traps() -> Vec<u8> {
        let mut exports = vec![6]; // name, kind (0 func, 2 memory), index
        for (name, kind, index) in [
            ("memory", 2, 0),
            ("lattice_abi", 0, 0),
            ("lattice_alloc", 0, 1),
            ("lattice_init", 0, 2),
            ("lattice_step", 0, 3),
            ("lattice_snapshot", 0, 4),
        ] {
            exports.push(u8::try_from(name.len()).unwrap());
            exports.extend_from_slice(name.as_bytes());
            exports.extend([kind, index]);
        }
        let mut bytes = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]; // magic, version
        // Types: () -> i32, (i32) -> i32, (i32, i32, i32) -> i64, () -> i64.
        bytes.extend([
            0x01, 0x15, 0x04, 0x60, 0x00, 0x01, 0x7f, 0x60, 0x01, 0x7f, 0x01, 0x7f,
        ]);
        bytes.extend([
            0x60, 0x03, 0x7f, 0x7f, 0x7f, 0x01, 0x7e, 0x60, 0x00, 0x01, 0x7e,
        ]);
        bytes.extend([0x03, 0x06, 0x05, 0x00, 0x01, 0x02, 0x02, 0x03]); // functions
        bytes.extend([0x05, 0x03, 0x01, 0x00, 0x01]); // memory: one page
        bytes.extend([0x07, u8::try_from(exports.len()).unwrap()]);
        bytes.extend(exports);
        bytes.extend([0x0a, 0x1f, 0x05]); // code: five bodies
        bytes.extend([0x04, 0x00, 0x41, 0x00, 0x0b]); // abi: 0
        bytes.extend([0x05, 0x00, 0x41, 0xc0, 0x00, 0x0b]); // alloc: buffers at 64
        bytes.extend([0x09, 0x00, 0x42, 0x85, 0x80, 0x80, 0x80, 0xc0, 0x00, 0x0b]); // init: 4 << 32 | 5
        bytes.extend([0x04, 0x00, 0x42, 0x04, 0x0b]); // step: 0 << 32 | 4
        bytes.extend([0x03, 0x00, 0x00, 0x0b]); // snapshot: unreachable
        // Data at 0: `Step::default()` (4 bytes), then `Some(Step::default())` (5 bytes).
        bytes.extend([0x0b, 0x0f, 0x01, 0x00, 0x41, 0x00, 0x0b, 0x09]);
        bytes.extend([0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00]);
        bytes
    }

    /// 06-apps.md, ABI v0: a trap in a snapshot for a new reader fails the instance, and
    /// `worker/apps` shows it.
    #[test]
    fn a_snapshot_trap_fails_the_instance() {
        use lattice_app::InstancePhase;

        let (b, package) = builtin(lattice_app_echo::APP_ID);
        let bytes = runner_whose_snapshot_traps();
        let app = WasmApp::load(&engine().unwrap(), &bytes, Limits::default()).unwrap();
        let runner = Arc::new(move |params: &[u8], mode: Mode| app.instantiate(params, mode));
        let mut apps = AppsRunner::new(BootEpoch::from_unix_millis(0));
        apps.install(b.package(), Installed::new(package.manifest, runner));
        let iid = create(&mut apps).unwrap();

        let (sync, effects) = apps.state_sync(iid, None);
        assert!(matches!(sync, Some(StateSync::Full { bytes, .. }) if bytes.is_empty()));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AppsEffect::AppsChanged { .. })),
            "decks learn the instance failed: {effects:?}"
        );
        let phases: Vec<_> = apps.records().iter().map(|r| r.phase()).collect();
        assert_eq!(phases, [InstancePhase::Failed]);
    }

    fn viewer(id: &str) -> lattice_wasm::WasmViewer {
        let (_, package) = builtin(id);
        lattice_wasm::WasmViewerModule::load(&engine().unwrap(), &package.viewer, Limits::default())
            .unwrap()
            .instantiate()
    }

    #[test]
    fn the_echo_viewer_as_wasm_follows_the_state_and_sends_what_is_submitted() {
        use lattice_app::ReplicaEvent;
        use lattice_app::view::{DynViewer, EventKind, UiEvent, Widget};

        let mut apps = runner_with(Limits::default());
        let iid = create(&mut apps).unwrap();
        let mut view = viewer(lattice_app_echo::APP_ID);
        let Some(StateSync::Full { version, bytes }) = apps.state_sync(iid, None).0 else {
            panic!("full state");
        };
        assert_eq!(view.load(version, &bytes), ReplicaEvent::Changed);

        // The field (key 4) submits; the viewer answers with the same bytes a client sends.
        let field = view
            .render()
            .nodes()
            .iter()
            .find(|n| matches!(n.widget, Widget::Input { .. }))
            .map(|n| n.key)
            .unwrap();
        let submit = UiEvent {
            key: field,
            kind: EventKind::Submit("from the viewer".to_owned()),
        };
        let actions = view.handle(&submit);
        assert_eq!(actions, [send("from the viewer")]);

        let (effects, reply) = apps.on_instance_action(iid, &actions[0]);
        assert!(reply.is_ok());
        let (version, delta) = effects
            .iter()
            .find_map(|e| match e {
                AppsEffect::Delta { version, bytes, .. } => Some((*version, bytes.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(view.apply(version, &delta), ReplicaEvent::Changed);
        assert_eq!(view.version(), Some(version));
        assert_eq!(
            view.apply(version, &delta),
            ReplicaEvent::Resync,
            "same version twice"
        );
        let shown = format!("{:?}", view.render());
        assert!(shown.contains("from the viewer"), "{shown}");
        assert!(!view.is_dead());
    }
}
