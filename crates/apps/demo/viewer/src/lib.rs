#![doc = include_str!("../README.md")]

use std::sync::{Mutex, MutexGuard};

use lattice_demo_common::ViewerLogic;

#[expect(
    clippy::too_many_arguments,
    reason = "wit-bindgen generates the fixed ABI support function signature"
)]
mod bindings {
    wit_bindgen::generate!({
        world: "viewer",
        path: "../../../app-sdk/wasm-runtime/wit",
    });
}

use bindings::{Action, Guest, RenderEnv};

struct Component;

#[expect(
    clippy::disallowed_types,
    reason = "WIT exports are static functions; the component instance is single-threaded, host invocation ordering serializes calls, and this mutex is the sole owner boundary for guest state"
)]
static STATE: Mutex<ViewerLogic> = Mutex::new(ViewerLogic::new());

fn lock_state() -> Result<MutexGuard<'static, ViewerLogic>, String> {
    STATE
        .lock()
        .map_err(|_| "demo viewer state lock poisoned".to_owned())
}

impl Guest for Component {
    fn load(bytes: Vec<u8>) -> Result<(), String> {
        let mut state = lock_state()?;
        state.load(&bytes).map_err(|error| error.to_string())
    }

    fn render(_env: RenderEnv) -> Vec<u8> {
        match STATE.lock() {
            Ok(state) => state.render(),
            Err(_) => Vec::new(),
        }
    }

    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
        let state = lock_state()?;
        let actions = state.handle(&event).map_err(|error| error.to_string())?;
        Ok(actions
            .into_iter()
            .map(|action| Action {
                method: action.method().to_owned(),
                payload: action.payload().to_vec(),
            })
            .collect())
    }
}

// The generated component-export ABI is the one unavoidable unsafe boundary;
// wit-bindgen owns its exact symbol names and canonical low-level representations.
#[allow(unsafe_code)]
mod exported {
    use super::{Component, bindings};

    bindings::export!(Component with_types_in bindings);
}
