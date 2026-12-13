//! Crash fixture viewer implementing the exact `lattice:app@1.0.0` viewer
//! world. Test-only: never shipped in any package.
//!
//! `load` accepts any committed state and `handle` returns no actions, but
//! every `render` panics, so each render invocation is a guest trap.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../../../app-sdk/wasm-runtime/wit",
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn render(_env: RenderEnv) -> Vec<u8> {
        panic!("render-trap fixture panic")
    }

    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(Vec::new())
    }
}

export!(Component);
