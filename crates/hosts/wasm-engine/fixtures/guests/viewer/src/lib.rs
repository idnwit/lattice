//! Viewer fixture guest implementing the exact `lattice:app@1.0.0` viewer
//! world. Input bytes select misbehavior so host tests can exercise traps,
//! resource exhaustion, app errors, and contract-violating outputs.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../../app-sdk/wasm-runtime/wit",
});

struct Component;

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
    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        declared_error(&state, "load failed")
    }

    fn render(env: RenderEnv) -> Vec<u8> {
        let mut out = b"tree:".to_vec();
        out.extend_from_slice(env.instance.as_bytes());
        out
    }

    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
        behavior(&event);
        if event.starts_with(b"bigactions") {
            let action = Action {
                method: "echo".to_string(),
                payload: Vec::new(),
            };
            return Ok(vec![action; 65]);
        }
        if event.starts_with(b"badmethod") {
            return Ok(vec![Action {
                method: "bad.method".to_string(),
                payload: Vec::new(),
            }]);
        }
        declared_error(&event, "handle failed")?;
        Ok(vec![Action {
            method: "echo".to_string(),
            payload: event,
        }])
    }
}

export!(Component);
