//! Conforming `lattice:app@1.1.0` runner fixture exercising process host
//! calls, `state-delta`, `process-event`, and read-only `query`.

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.1.0",
});

use lattice::app::types::{ProcRef, Signal, Size};

struct Component;

static mut PROC: ProcRef = ProcRef { proc: 1, epoch: 1 };
static mut DELTA_MODE: u8 = 0;
static mut STATE_MODE: u8 = 0;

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

fn stored_proc() -> ProcRef {
    unsafe { PROC }
}

fn store_proc(proc: ProcRef) {
    unsafe { PROC = proc };
}

fn process_size() -> Size {
    Size { cols: 80, rows: 24 }
}

fn spawn() -> Result<(), String> {
    let proc = lattice::app::process_host::spawn("shell", process_size())
        .map_err(|error| error.name().to_string())?;
    store_proc(proc);
    Ok(())
}

fn run_process_call(method: &str, payload: &[u8]) -> Result<(), String> {
    match method {
        "spawn" => spawn(),
        "write" => lattice::app::process_host::write(stored_proc(), payload)
            .map_err(|error| error.name().to_string()),
        "resize" => lattice::app::process_host::resize(stored_proc(), Size { cols: 100, rows: 40 })
            .map_err(|error| error.name().to_string()),
        "signal" => lattice::app::process_host::signal(stored_proc(), Signal::Term)
            .map_err(|error| error.name().to_string()),
        "finish" => lattice::app::process_host::finish()
            .map_err(|error| error.name().to_string()),
        "spawn_bad_size" => lattice::app::process_host::spawn("shell", Size { cols: 0, rows: 0 })
            .map(|_| ())
            .map_err(|error| error.name().to_string()),
        "spawn-fail" => Err("intent failed".to_string()),
        _ => Ok(()),
    }
}

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        behavior(&params);
        if params.starts_with(b"fail") {
            return Err("init failed".to_string());
        }
        Ok(())
    }

    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        if state.starts_with(b"fail") {
            return Err("load failed".to_string());
        }
        Ok(())
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        behavior(&payload);
        match method.as_str() {
            "delta" => unsafe { DELTA_MODE = 1 },
            "delta_empty" => unsafe { DELTA_MODE = 0 },
            "delta_big" => unsafe { DELTA_MODE = 2 },
            "bigstate" => unsafe { STATE_MODE = 1 },
            "fail" => return Err("intent failed".to_string()),
            "spawn" | "write" | "resize" | "signal" | "finish" | "spawn_bad_size" => {
                run_process_call(&method, &payload)?;
            }
            "spawn_then_fail" => {
                spawn()?;
                return Err("intent failed".to_string());
            }
            "spawn_then_bad_state" => {
                spawn()?;
                unsafe { STATE_MODE = 2 };
            }
            "spawn_then_change_state" => {
                spawn()?;
                unsafe { STATE_MODE = 3 };
            }
            "spawn-fail" => return Err("intent failed".to_string()),
            _ => {}
        }
        Ok(())
    }

    fn state() -> Vec<u8> {
        match unsafe { STATE_MODE } {
            1 => vec![7_u8; 1_048_449],
            2 => vec![0xff],
            3 => vec![1, 1],
            _ => vec![0],
        }
    }

    fn state_delta() -> Vec<u8> {
        match unsafe { DELTA_MODE } {
            0 => Vec::new(),
            1 => b"delta".to_vec(),
            _ => vec![0_u8; 1_048_513],
        }
    }

    fn process_event(event: ProcEvent) -> Result<(), String> {
        match &event {
            ProcEvent::Output(output) => {
                behavior(&output.bytes);
                if output.bytes.starts_with(b"fail") {
                    return Err("process event failed".to_string());
                }
                if output.bytes == b"spawn" {
                    spawn()?;
                }
                if output.bytes == b"finish" {
                    lattice::app::process_host::finish()
                        .map_err(|error| error.name().to_string())?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        behavior(&payload);
        match method.as_str() {
            "echo" => Ok(payload),
            "fail" => Err("query failed".to_string()),
            "call_process" => {
                lattice::app::process_host::spawn("shell", process_size())
                    .map_err(|error| error.name().to_string())?;
                Ok(b"discarded".to_vec())
            }
            "big" => Ok(vec![0_u8; 1_048_449]),
            "fail-big" => Err("e".repeat(5000)),
            _ => Ok(payload),
        }
    }
}

export!(Component);
