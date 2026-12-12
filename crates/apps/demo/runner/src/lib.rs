#![doc = include_str!("../README.md")]

use std::sync::{Mutex, MutexGuard};

use lattice_demo_common::RunnerLogic;

mod bindings {
    wit_bindgen::generate!({
        world: "runner",
        path: "../../../app-sdk/wasm-runtime/wit",
    });
}

use bindings::Guest;

struct Component;

#[expect(
    clippy::disallowed_types,
    reason = "WIT exports are static functions; the component instance is single-threaded, host invocation ordering serializes calls, and this mutex is the sole owner boundary for guest state"
)]
static STATE: Mutex<RunnerLogic> = Mutex::new(RunnerLogic::new());

fn lock_state() -> Result<MutexGuard<'static, RunnerLogic>, String> {
    STATE
        .lock()
        .map_err(|_| "demo runner state lock poisoned".to_owned())
}

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        let mut state = lock_state()?;
        state.init(&params).map_err(|error| error.to_string())
    }

    fn load(bytes: Vec<u8>) -> Result<(), String> {
        let mut state = lock_state()?;
        state.load(&bytes).map_err(|error| error.to_string())
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        let mut state = lock_state()?;
        state
            .intent(&method, &payload)
            .map_err(|error| error.to_string())
    }

    fn state() -> Vec<u8> {
        match STATE.lock() {
            Ok(state) => state.state_bytes(),
            Err(_) => Vec::new(),
        }
    }
}

// The generated component-export ABI is the one unavoidable unsafe boundary;
// wit-bindgen owns its exact symbol names and canonical low-level representations.
#[allow(unsafe_code)]
mod exported {
    use super::{Component, bindings};

    bindings::export!(Component with_types_in bindings);
}
