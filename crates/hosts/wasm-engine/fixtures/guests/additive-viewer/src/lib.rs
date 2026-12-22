//! Conforming `lattice:app@1.1.0` viewer fixture with one additive unknown
//! export. Input bytes select host capability calls and misbehavior.

wit_bindgen::generate!({
    world: "viewer",
    path: "wit",
});

struct Component;

static mut MODE: u8 = 0;

fn payload_string(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let len = text.len();
    let mut value = len;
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

fn set_mode(command: &[u8]) {
    if command.starts_with(b"settings-error") {
        unsafe { MODE = 1 };
    } else if command.starts_with(b"settings-trap") {
        unsafe { MODE = 2 };
    } else if command.starts_with(b"query-result-error") {
        unsafe { MODE = 3 };
    } else {
        unsafe { MODE = 0 };
    }
}

impl Guest for Component {
    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        set_mode(&state);
        if state == b"load-query" {
            lattice::app::query_host::query("search", b"from-load")?;
        }
        if state.starts_with(b"fail-load") {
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
        if event.starts_with(b"bigactions") {
            return Ok(vec![
                Action {
                    method: "echo".to_string(),
                    payload: Vec::new(),
                };
                65
            ]);
        }
        if event.starts_with(b"badmethod") {
            return Ok(vec![Action {
                method: "bad.method".to_string(),
                payload: Vec::new(),
            }]);
        }
        if event == b"effect" {
            let payload = notify_payload("title", "body");
            lattice::app::effects_host::effect("notify", &payload)?;
        } else if event == b"bad-effect" {
            lattice::app::effects_host::effect("unknown", &[])?;
        } else if event == b"query" {
            lattice::app::query_host::query("search", b"payload")?;
        } else if event == b"query-twice" {
            lattice::app::query_host::query("first", b"")?;
            lattice::app::query_host::query("second", b"")?;
        } else if event == b"settings-snapshot-in-handle" {
            let _ = lattice::app::settings_host::settings_snapshot();
        } else if event == b"fail-big" {
            return Err("e".repeat(5000));
        } else if event.starts_with(b"fail") {
            return Err("handle failed".to_string());
        }
        Ok(vec![Action {
            method: "echo".to_string(),
            payload: event,
        }])
    }

    fn settings_changed() -> Result<(), String> {
        let mode = unsafe { MODE };
        if mode == 1 {
            return Err("settings failed".to_string());
        }
        if mode == 2 {
            panic!("settings trap");
        }
        let _snapshot = lattice::app::settings_host::settings_snapshot();
        Ok(())
    }

    fn query_result(method: String, response: Option<Vec<u8>>) -> Result<(), String> {
        let mode = unsafe { MODE };
        if mode == 3 {
            return Err("query result failed".to_string());
        }
        if response.as_deref() == Some(b"chain".as_slice()) {
            lattice::app::effects_host::effect("notify", &notify_payload("title", "body"))?;
            lattice::app::query_host::query("search", b"next")?;
        }
        if method == "fail" {
            return Err("query result rejected".to_string());
        }
        if response.as_deref() == Some(b"fail".as_slice()) {
            return Err("bad response".to_string());
        }
        Ok(())
    }

    fn extra() -> String {
        "additive".to_string()
    }
}

export!(Component);
