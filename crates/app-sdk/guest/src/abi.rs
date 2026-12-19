//! Generated `lattice:app@1.0.0` bindings and the nested `v1_1` and `v1_2`
//! generated `lattice:app@1.1.0` / `lattice:app@1.2.0` bindings: the only
//! unsafe code of the SDK.
//!
//! SAFETY: every unsafe item here is emitted by `wit-bindgen`, which owns the
//! canonical-ABI lifting, lowering, and symbol names of both worlds. Its
//! soundness rests on three facts this crate upholds:
//!
//! 1. The bindings come from the committed WIT snapshot the host checks
//!    (WA-1), so guest and host agree on every signature.
//! 2. A component instance is single-threaded and the host serializes every
//!    invocation (WR-33), so no export runs concurrently or re-entrantly.
//! 3. No export holds a pointer into guest memory past its own return.
//!
//! Exports are not emitted here. The `export_runner!` and `export_viewer!`
//! macros expand the generated export macros in the app crate, so a module
//! only carries the world it exports.

/// Runner-world bindings and their `export_runner_world!` macro.
#[doc(hidden)]
pub mod runner {
    wit_bindgen::generate!({
        world: "runner",
        path: "../wasm-runtime/wit",
        pub_export_macro: true,
        export_macro_name: "export_runner_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
    });
}

/// Viewer-world bindings and their `export_viewer_world!` macro.
#[expect(
    clippy::too_many_arguments,
    reason = "wit-bindgen generates the fixed ABI support function signature"
)]
#[doc(hidden)]
pub mod viewer {
    wit_bindgen::generate!({
        world: "viewer",
        path: "../wasm-runtime/wit",
        pub_export_macro: true,
        export_macro_name: "export_viewer_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
    });
}

#[path = "abi_v1_1.rs"]
pub(crate) mod v1_1;

#[cfg(feature = "v1_2")]
#[path = "abi_v1_2.rs"]
pub(crate) mod v1_2;

#[cfg(feature = "async")]
#[path = "abi_v1_3.rs"]
pub(crate) mod v1_3;

#[cfg(feature = "v1_4")]
#[path = "abi_v1_4.rs"]
pub(crate) mod v1_4;
