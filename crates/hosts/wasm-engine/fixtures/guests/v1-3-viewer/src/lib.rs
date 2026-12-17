//! Conforming `lattice:app@1.3.0` viewer fixture with settings host calls.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.3.0",
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    fn render(env: RenderEnv) -> Vec<u8> {
        let mut out = b"tree:".to_vec();
        out.extend_from_slice(env.instance.as_bytes());
        out
    }
    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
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
