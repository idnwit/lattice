//! Generated `lattice:app@1.2.0` bindings under the parent `abi` module's
//! single `#[allow(unsafe_code)]` and SAFETY argument. The WIT copy under
//! `wit/1.2.0-guest` differs from the normative snapshot only in its world
//! names (`viewer-guest-v12`, `runner-guest-v12`).

/// Runner-world 1.2.0 bindings and their `export_runner_v1_2_world!` macro.
#[doc(hidden)]
pub mod runner_v1_2 {
    wit_bindgen::generate!({
        path: "../wasm-runtime/wit/1.2.0-guest",
        world: "runner-guest-v12",
        pub_export_macro: true,
        export_macro_name: "export_runner_v1_2_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
        disable_custom_section_link_helpers: true,
    });
}

/// Viewer-world 1.2.0 bindings and their `export_viewer_v1_2_world!` macro.
#[expect(
    clippy::too_many_arguments,
    reason = "wit-bindgen generates the fixed ABI support function signature"
)]
#[doc(hidden)]
pub mod viewer_v1_2 {
    wit_bindgen::generate!({
        world: "viewer-guest-v12",
        path: "../wasm-runtime/wit/1.2.0-guest",
        pub_export_macro: true,
        export_macro_name: "export_viewer_v1_2_world",
        runtime_path: "::lattice_app_guest::__private::wit_bindgen::rt",
        disable_custom_section_link_helpers: true,
    });
}
