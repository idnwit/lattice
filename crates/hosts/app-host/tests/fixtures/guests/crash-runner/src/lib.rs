//! Crash fixture runner implementing the exact `lattice:app@1.0.0` runner
//! world. Test-only: never shipped in any package.
//!
//! Its committed state is one sync-state string leaf naming the armed crash
//! mode: `idle`, `loop`, `grow`, or `panic`. Intent `arm_<mode>` commits the
//! mode. Intent `crash` and every later `load` of an armed state misbehave in
//! that mode, so the triggering intent and every recovery transaction fail
//! with the same failure class until the host stops at its failure budget.

use std::cell::RefCell;

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../../app-sdk/wasm-runtime/wit",
});

/// Postcard variant index of `Node::String` in `lattice-sync-state`.
const NODE_STRING_TAG: u8 = 3;
/// Larger than the 64 MiB `MAX_GUEST_MEMORY_BYTES` instance cap.
const GROW_BYTES: usize = 80 * 1024 * 1024;

thread_local! {
    static MODE: RefCell<String> = RefCell::new("idle".to_owned());
}

/// Canonical `Node::String(mode)` encoding; every mode is under 128 bytes.
fn encode_mode(mode: &str) -> Vec<u8> {
    let mut bytes = vec![NODE_STRING_TAG, mode.len() as u8];
    bytes.extend_from_slice(mode.as_bytes());
    bytes
}

fn decode_mode(bytes: &[u8]) -> Option<String> {
    match bytes {
        [NODE_STRING_TAG, len, rest @ ..] if usize::from(*len) == rest.len() => {
            String::from_utf8(rest.to_vec()).ok()
        }
        _ => None,
    }
}

fn misbehave(mode: &str) {
    match mode {
        "loop" => {
            let mut counter = 0u64;
            loop {
                counter = counter.wrapping_add(1);
                core::hint::black_box(counter);
            }
        }
        "grow" => {
            let mut memory = Vec::<u8>::with_capacity(GROW_BYTES);
            memory.resize(GROW_BYTES, 1);
            core::hint::black_box(&memory);
            core::mem::forget(memory);
        }
        "panic" => panic!("crash fixture panic"),
        _ => {}
    }
}

struct Component;

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        if !params.is_empty() {
            return Err("init params must be empty".to_owned());
        }
        MODE.with(|mode| *mode.borrow_mut() = "idle".to_owned());
        Ok(())
    }

    fn load(state: Vec<u8>) -> Result<(), String> {
        let Some(loaded) = decode_mode(&state) else {
            return Err("invalid crash fixture state".to_owned());
        };
        misbehave(&loaded);
        MODE.with(|mode| *mode.borrow_mut() = loaded);
        Ok(())
    }

    fn intent(method: String, _payload: Vec<u8>) -> Result<(), String> {
        match method.as_str() {
            "arm_loop" | "arm_grow" | "arm_panic" => {
                let armed = method.trim_start_matches("arm_").to_owned();
                MODE.with(|mode| *mode.borrow_mut() = armed);
                Ok(())
            }
            "crash" => {
                MODE.with(|mode| misbehave(&mode.borrow()));
                Ok(())
            }
            _ => Err("unknown crash fixture intent".to_owned()),
        }
    }

    fn state() -> Vec<u8> {
        MODE.with(|mode| encode_mode(&mode.borrow()))
    }
}

export!(Component);
