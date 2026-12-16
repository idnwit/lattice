//! Conforming `lattice:app@1.2.0` runner fixture exercising both a process
//! host call and a read-only `fs-host` call during `query`.

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.2.0",
});

use lattice::app::types::Size;
use lattice::app::{fs_host, process_host};

struct Component;

impl Guest for Component {
    fn init(_params: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn intent(_method: String, _payload: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn state() -> Vec<u8> {
        vec![0]
    }

    fn state_delta() -> Vec<u8> {
        Vec::new()
    }

    fn process_event(_event: ProcEvent) -> Result<(), String> {
        Ok(())
    }

    fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        match method.as_str() {
            "call_both" => {
                let _ = process_host::spawn("shell", Size { cols: 80, rows: 24 })
                    .map_err(|error| error.name().to_string())?;
                let text = fs_host::read_text("x").map_err(|error| error.name().to_string())?;
                Ok(format!("{text}:discarded").into_bytes())
            }
            "call_fs" => fs_host::read_text("x")
                .map(String::into_bytes)
                .map_err(|error| error.name().to_string()),
            _ => Ok(payload),
        }
    }
}

export!(Component);
