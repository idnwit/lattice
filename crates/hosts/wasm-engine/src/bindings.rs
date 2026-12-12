//! Typed component bindings generated from the byte-exact v1 WIT snapshot
//! of the contract crate. The WIT text is never copied or forked.

pub(crate) mod viewer_bindings {
    wasmtime::component::bindgen!({
        world: "viewer",
        path: "../../app-sdk/wasm-runtime/wit",
    });
}

pub(crate) mod runner_bindings {
    wasmtime::component::bindgen!({
        world: "runner",
        path: "../../app-sdk/wasm-runtime/wit",
    });
}
