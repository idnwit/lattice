//! Nonconforming 1.2.0 viewer fixture importing the runner-only `fs-host`
//! interface; rejected fail-closed.

wit_bindgen::generate!({
    world: "viewer",
    path: "wit",
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        let _ = lattice::app::fs_host::read_text("x");
        Ok(())
    }
    fn render(env: RenderEnv) -> Vec<u8> { env.instance.into_bytes() }
    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> { Ok(Vec::new()) }
    fn settings_changed() -> Result<(), String> { Ok(()) }
    fn query_result(_method: String, _response: Option<Vec<u8>>) -> Result<(), String> { Ok(()) }
}

export!(Component);
