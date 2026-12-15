//! Generated `lattice:app@1.1.0` bindings under the parent `abi` module's
//! single `#[allow(unsafe_code)]` and SAFETY argument. This module is separate
//! from the 1.0.0 bindings so a 1.0.0 guest does not link the 1.1.0 custom
//! sections. The WIT copy under `wit/1.1.0-guest` differs from the normative
//! snapshot only in its world names (`viewer-guest`, `runner-guest`), which
//! keeps wit-bindgen's exported macro names distinct from the 1.0.0 worlds;
//! component interfaces and export function names stay exact.

/// Runner-world 1.1.0 bindings and their `export_runner_v1_1_world!` macro.
#[doc(hidden)]
pub mod runner_v1_1 {
    wit_bindgen::generate!({
        path: "../wasm-runtime/wit/1.1.0-guest",
        world: "runner-guest",
        pub_export_macro: true,
        export_macro_name: "export_runner_v1_1_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
        disable_custom_section_link_helpers: true,
    });
}

/// Viewer-world 1.1.0 bindings and their `export_viewer_v1_1_world!` macro.
#[expect(
    clippy::too_many_arguments,
    reason = "wit-bindgen generates the fixed ABI support function signature"
)]
#[doc(hidden)]
pub mod viewer_v1_1 {
    wit_bindgen::generate!({
        world: "viewer-guest",
        path: "../wasm-runtime/wit/1.1.0-guest",
        pub_export_macro: true,
        export_macro_name: "export_viewer_v1_1_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
        disable_custom_section_link_helpers: true,
    });
}
