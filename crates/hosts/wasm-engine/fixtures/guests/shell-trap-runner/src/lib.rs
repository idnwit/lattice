//! Test-only `lattice:app@1.1.0` runner fixture that spawns its shell in
//! `init`, forwards intents to it, and traps on a `trap` intent payload so
//! live recovery tests can exercise real daemon replay with shell state.

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.1.0",
});

use lattice::app::types::{ProcRef, Signal, Size};

struct Component;

static mut PROC: ProcRef = ProcRef { proc: 1, epoch: 1 };

fn behavior(payload: &[u8]) {
    if payload.starts_with(b"trap") {
        panic!("guest-triggered trap");
    }
}

fn stored_proc() -> ProcRef {
    unsafe { PROC }
}

fn store_proc(proc: ProcRef) {
    unsafe { PROC = proc };
}

fn spawn() -> Result<(), String> {
    let proc = lattice::app::process_host::spawn("shell", Size { cols: 80, rows: 24 })
        .map_err(|error| error.name().to_string())?;
    store_proc(proc);
    Ok(())
}

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        behavior(&params);
        spawn()
    }

    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        Ok(())
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        behavior(&payload);
        match method.as_str() {
            "spawn" => spawn(),
            "write" => lattice::app::process_host::write(stored_proc(), &payload)
                .map_err(|error| error.name().to_string()),
            "resize" => lattice::app::process_host::resize(
                stored_proc(),
                Size { cols: 100, rows: 40 },
            )
            .map_err(|error| error.name().to_string()),
            "signal" => lattice::app::process_host::signal(stored_proc(), Signal::Term)
                .map_err(|error| error.name().to_string()),
            "finish" => lattice::app::process_host::finish()
                .map_err(|error| error.name().to_string()),
            _ => Ok(()),
        }
    }

    fn state() -> Vec<u8> {
        vec![0]
    }

    fn state_delta() -> Vec<u8> {
        Vec::new()
    }

    fn process_event(event: ProcEvent) -> Result<(), String> {
        if let ProcEvent::Output(output) = event {
            behavior(&output.bytes);
        }
        Ok(())
    }

    fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        behavior(&payload);
        match method.as_str() {
            "echo" => Ok(payload),
            _ => Ok(payload),
        }
    }
}

export!(Component);
