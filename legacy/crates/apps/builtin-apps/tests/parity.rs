//! The built-in packages run as wasm beside their native builds (D42, D43).
//!
//! The terminal guest gives the same state and the same view tree as its native build, and a
//! viewer module obeys its limits. The modules come from the packages this crate builds and
//! embeds, so this tests what a deck ships.

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod parity {
    use lattice_app::Mode;
    use lattice_app_echo::EchoState;
    use lattice_builtin_apps::Builtin;
    use lattice_package::Package;
    use lattice_wasm::{Limits, WasmApp, engine};

    fn builtin(id: &str) -> (&'static Builtin, Package) {
        let b = lattice_builtin_apps::by_id(id).unwrap();
        (b, Package::verify(&b.package(), b.bytes).unwrap())
    }

    #[test]
    fn the_terminal_as_wasm_gives_the_same_state_as_its_native_build() {
        use lattice_app::{Effect, Input, ProcRef, hosted};
        use lattice_app_terminal::{TermParams, TermState, Terminal, TerminalApiRunner};

        let (_, package) = builtin(lattice_app_terminal::APP_ID);
        let app = WasmApp::load(&engine().unwrap(), &package.runner, Limits::default()).unwrap();
        let params =
            lattice_state::encode(&TermParams::new("/tmp".to_owned()).with_size(40, 5)).unwrap();
        let (mut guest, started) = app.instantiate(&params, Mode::Live).unwrap();
        let (mut native, native_started) =
            hosted::<TerminalApiRunner<Terminal>>(&params, Mode::Live).unwrap();
        assert_eq!(started, native_started);
        assert!(
            started
                .effects
                .iter()
                .any(|e| matches!(e, Effect::Spawn { template, .. } if template == "shell"))
        );

        let proc = ProcRef::from_raw(1);
        let output = b"hello \x1b[1;31mred\x1b[0m\r\nline two\r\n$ ";
        let step = guest.step(Input::Output(proc, output), Mode::Live);
        assert_eq!(step, native.step(Input::Output(proc, output), Mode::Live));
        assert!(step.delta.is_some());
        assert_eq!(guest.snapshot(), native.snapshot());

        let state: TermState = lattice_state::decode(&guest.snapshot()).unwrap();
        let first = state
            .screen()
            .iter()
            .next()
            .map(|r| r.get().text())
            .unwrap();
        assert!(first.starts_with("hello red"), "{first:?}");
    }

    fn viewer(id: &str) -> lattice_wasm::WasmViewer {
        let (_, package) = builtin(id);
        lattice_wasm::WasmViewerModule::load(&engine().unwrap(), &package.viewer, Limits::default())
            .unwrap()
            .instantiate()
    }

    #[test]
    fn the_terminal_viewer_as_wasm_draws_what_its_native_build_draws() {
        use lattice_app::view::{DynViewer, ViewerCore};
        use lattice_app::{Input, ProcRef, hosted};
        use lattice_app_terminal::{TermParams, TermViewer, Terminal, TerminalApiRunner};

        let params =
            lattice_state::encode(&TermParams::new("/tmp".to_owned()).with_size(40, 5)).unwrap();
        let (mut runner, _) = hosted::<TerminalApiRunner<Terminal>>(&params, Mode::Live).unwrap();
        let output = b"hello \x1b[1;31mred\x1b[0m\r\n$ ";
        runner.step(Input::Output(ProcRef::from_raw(1), output), Mode::Live);
        let state = runner.snapshot();

        let mut wasm = viewer(lattice_app_terminal::APP_ID);
        let mut native = ViewerCore::<TermViewer>::default();
        assert_eq!(wasm.load(3, &state), native.load(3, &state));
        assert_eq!(wasm.render(), native.render());
        assert!(!wasm.render().nodes().is_empty());
    }

    #[test]
    fn a_viewer_out_of_fuel_is_dead_and_a_runner_module_is_no_viewer() {
        use lattice_app::ReplicaEvent;
        use lattice_app::view::DynViewer;
        use lattice_wasm::WasmViewerModule;

        let (_, package) = builtin(lattice_app_echo::APP_ID);
        let engine = engine().unwrap();
        let module = WasmViewerModule::load(&engine, &package.viewer, Limits::default()).unwrap();
        let tight = Limits {
            fuel_per_call: 10,
            ..Limits::default()
        };
        let mut view = module.with_limits(tight).instantiate();
        let state = lattice_state::encode(&EchoState::default()).unwrap();
        assert_eq!(view.load(0, &state), ReplicaEvent::Resync);
        assert!(view.is_dead());
        assert!(view.render().nodes().is_empty());

        let err = WasmViewerModule::load(&engine, &package.runner, Limits::default()).unwrap_err();
        assert_eq!(err.code(), "wasm.export");
    }
}
