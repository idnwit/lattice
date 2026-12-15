//! Nonconforming 1.1 viewer fixture whose settings-changed export has the
//! wrong result type.

wit_bindgen::generate!({
    world: "viewer",
    path: "wit",
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> { Ok(()) }
    fn render(env: RenderEnv) -> Vec<u8> { env.instance.into_bytes() }
    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> { Ok(Vec::new()) }
    fn settings_changed() -> Vec<u8> { Vec::new() }
    fn query_result(_method: String, _response: Option<Vec<u8>>) -> Result<(), String> { Ok(()) }
}

export!(Component);
