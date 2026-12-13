//! Crash fixture viewer implementing the exact `lattice:app@1.0.0` viewer
//! world. Test-only: never shipped in any package.
//!
//! Every `load` panics, so the viewer never reaches `render`.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../../../app-sdk/wasm-runtime/wit",
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        panic!("load-trap fixture panic")
    }

    fn render(_env: RenderEnv) -> Vec<u8> {
        Vec::new()
    }

    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(Vec::new())
    }
}

export!(Component);
