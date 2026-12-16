//! Nonconforming 1.2.0 runner fixture whose `fs-host.read-text` has the
//! wrong result type.

wit_bindgen::generate!({
    world: "runner",
    path: "wit",
});

struct Component;

impl Guest for Component {
    fn init(_params: Vec<u8>) -> Result<(), String> { Ok(()) }
    fn load(_state: Vec<u8>) -> Result<(), String> { Ok(()) }
    fn intent(_method: String, _payload: Vec<u8>) -> Result<(), String> { Ok(()) }
    fn state() -> Vec<u8> { vec![0] }
    fn state_delta() -> Vec<u8> { Vec::new() }
    fn process_event(_event: ProcEvent) -> Result<(), String> { Ok(()) }
    fn query(_method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        let _ = lattice::app::fs_host::read_text("x").map_err(|e| e.name().to_string())?;
        Ok(payload)
    }
}

export!(Component);
