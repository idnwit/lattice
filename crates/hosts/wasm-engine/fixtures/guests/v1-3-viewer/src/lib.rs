//! Conforming `lattice:app@1.3.0` viewer fixture with settings, effects,
//! and query host calls. Input bytes select capability calls and misbehavior
//! so host tests can exercise grants, limits, traps, and dead-instance
//! refusal on the 1.3.0 viewer compile path.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.3.0",
});

struct Component;

fn payload_string(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut value = text.len();
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out.extend_from_slice(text.as_bytes());
    out
}

fn notify_payload(title: &str, body: &str) -> Vec<u8> {
    let mut out = payload_string(title);
    out.extend_from_slice(&payload_string(body));
    out
}

fn behavior(command: &[u8]) {
    if command.starts_with(b"grow") {
        let mut memory = Vec::with_capacity(80 * 1024 * 1024);
        memory.resize(80 * 1024 * 1024, 1);
        core::hint::black_box(&memory);
        core::mem::forget(memory);
    }
    if command.starts_with(b"loop") {
        let mut counter = 0_u64;
        loop {
            counter = counter.wrapping_add(1);
            core::hint::black_box(counter);
        }
    }
    if command.starts_with(b"trap") {
        panic!("guest-triggered trap");
    }
}

impl Guest for Component {
    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        if state.starts_with(b"fail") {
            return Err("load failed".to_string());
        }
        Ok(())
    }
    fn render(env: RenderEnv) -> Vec<u8> {
        let mut out = b"tree:".to_vec();
        out.extend_from_slice(env.instance.as_bytes());
        out
    }
    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
        behavior(&event);
        if event == b"effect" {
            let payload = notify_payload("title", "body");
            lattice::app::effects_host::effect("notify", &payload)?;
        } else if event == b"query" {
            lattice::app::query_host::query("search", b"payload")?;
        } else if event.starts_with(b"fail") {
            return Err("handle failed".to_string());
        }
        Ok(vec![Action {
            method: "echo".to_string(),
            payload: event,
        }])
    }
    fn settings_changed() -> Result<(), String> {
        let _snapshot = lattice::app::settings_host::settings_snapshot();
        Ok(())
    }
    fn query_result(_method: String, _response: Option<Vec<u8>>) -> Result<(), String> {
        Ok(())
    }
}

export!(Component);
