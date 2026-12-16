//! Typed component bindings generated from the byte-exact WIT snapshots of
//! the contract crate. The WIT text is never copied or forked.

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

pub(crate) mod viewer_bindings_v1_1 {
    wasmtime::component::bindgen!({
        world: "viewer",
        path: "../../app-sdk/wasm-runtime/wit/1.1.0",
    });
}

pub(crate) mod runner_bindings_v1_1 {
    wasmtime::component::bindgen!({
        world: "runner",
        path: "../../app-sdk/wasm-runtime/wit/1.1.0",
    });
}

pub(crate) mod viewer_bindings_v1_2 {
    wasmtime::component::bindgen!({
        world: "viewer",
        path: "../../app-sdk/wasm-runtime/wit/1.2.0",
    });
}

pub(crate) mod runner_bindings_v1_2 {
    wasmtime::component::bindgen!({
        world: "runner",
        path: "../../app-sdk/wasm-runtime/wit/1.2.0",
    });
}
