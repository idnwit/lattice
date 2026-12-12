//! Runner fixture guest implementing the exact `lattice:app@1.0.0` runner
//! world. Input bytes select misbehavior so host tests can exercise traps,
//! resource exhaustion, app errors, and contract-violating outputs.

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../app-sdk/wasm-runtime/wit",
});

struct Component;

static mut STATE_MODE: u8 = 0;
static mut COUNTER: u64 = 0;

fn behavior(command: &[u8]) {
    if command.starts_with(b"grow") {
        let mut memory = Vec::with_capacity(80 * 1024 * 1024);
        memory.resize(80 * 1024 * 1024, 1);
        core::hint::black_box(&memory);
        core::mem::forget(memory);
    }
    if command.starts_with(b"loop") {
        unsafe {
            loop {
                COUNTER = COUNTER.wrapping_add(1);
                core::hint::black_box(COUNTER);
            }
        }
    }
    if command.starts_with(b"trap") {
        panic!("guest-triggered trap");
    }
    if command.starts_with(b"bigstate") {
        unsafe {
            STATE_MODE = 1;
        }
    }
}

fn declared_error(command: &[u8], fallback: &str) -> Result<(), String> {
    if command.starts_with(b"fail-big") {
        return Err("e".repeat(5000));
    }
    if command.starts_with(b"fail") {
        return Err(fallback.to_string());
    }
    Ok(())
}

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        behavior(&params);
        declared_error(&params, "init failed")
    }

    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        declared_error(&state, "load failed")
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        behavior(&payload);
        if method == "fail" {
            return Err("intent failed".to_string());
        }
        declared_error(&payload, "intent failed")
    }

    fn state() -> Vec<u8> {
        if unsafe { STATE_MODE } == 1 {
            vec![7u8; 1_048_449]
        } else {
            b"runner-state".to_vec()
        }
    }
}

export!(Component);
