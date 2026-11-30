//! The wasm host on hand-encoded modules (ABI v0, D43): import and snapshot traps.
//!
//! The built-in apps run as packages in `lattice-builtin-apps` (guest vs native parity) and in
//! `latticed` (through the worker's apps runner).

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod modules {
    use lattice_app::Mode;
    use lattice_wasm::{Limits, TRAP, WasmApp, engine};

    /// A hand-encoded ABI v0 runner: `lattice_init` gives `Some(Step::default())`,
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

    /// A trap in `lattice_snapshot` kills the runner like a trap in a step (lib.rs).
    #[test]
    fn a_runner_that_traps_in_snapshot_is_dead() {
        use lattice_app::{AppError, Input};

        let bytes = runner_whose_snapshot_traps();
        let app = WasmApp::load(&engine().unwrap(), &bytes, Limits::default()).unwrap();
        let (mut runner, started) = app.instantiate(&[], Mode::Live).unwrap();
        assert_eq!(started, lattice_app::Step::default());
        assert_eq!(runner.step(Input::Gap, Mode::Live).error, None, "alive");
        assert!(!runner.is_dead());
        assert!(runner.snapshot().is_empty(), "the snapshot trapped");
        assert!(runner.is_dead());
        let step = runner.step(Input::Action(&[0]), Mode::Live);
        assert_eq!(step.reply, Some(Err(AppError::platform(TRAP))));
    }

    #[test]
    fn a_module_with_imports_does_not_load() {
        // (module (import "env" "f" (func))): a minimal module with one import.
        let bytes = [
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type section: () -> ()
            0x02, 0x09, 0x01, 0x03, b'e', b'n', b'v', 0x01, b'f', 0x00, 0x00, // import env.f
        ];
        let err = WasmApp::load(&engine().unwrap(), &bytes, Limits::default()).unwrap_err();
        assert_eq!(err.code(), "wasm.import");
    }
}
