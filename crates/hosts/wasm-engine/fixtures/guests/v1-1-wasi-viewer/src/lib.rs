//! Nonconforming 1.1 viewer fixture importing WASI; rejected fail-closed.

wit_bindgen::generate!({
    world: "viewer",
    path: "wit",
    generate_all,
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        wasi::cli::exit::exit(0);
        Ok(())
    }
    fn render(env: RenderEnv) -> Vec<u8> { env.instance.into_bytes() }
    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> { Ok(Vec::new()) }
    fn settings_changed() -> Result<(), String> { Ok(()) }
    fn query_result(_method: String, _response: Option<Vec<u8>>) -> Result<(), String> { Ok(()) }
}

export!(Component);
