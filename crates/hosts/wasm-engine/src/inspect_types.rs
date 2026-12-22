//! Structural component-type predicates shared by 1.0.0 and 1.1.0
//! inspection, including the typed process capability records.

use wasmtime::component::types::{ComponentFunc, Type};

use lattice_wasm_runtime::World;

type TypePredicate = fn(&Type) -> bool;

pub(crate) fn signature_valid(world: World, export: &str, func: &ComponentFunc) -> bool {
    !func.async_() && signature_shape_valid(world, export, func)
}

pub(crate) fn signature_valid_v1_3(world: World, export: &str, func: &ComponentFunc) -> bool {
    let shape = signature_shape_valid(world, export, func);
    match world {
        World::Runner => func.async_() && shape,
        World::Viewer => !func.async_() && shape,
    }
}

fn signature_shape_valid(world: World, export: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    match (world, export) {
        (World::Runner, "init") => {
            exact_params(&params, &[("params", is_list_u8)])
                && exact_results(&results, &[is_unit_string_result])
        }
        (World::Runner, "load") | (World::Viewer, "load") => {
            exact_params(&params, &[("state", is_list_u8)])
                && exact_results(&results, &[is_unit_string_result])
        }
        (World::Runner, "intent") => {
            exact_params(&params, &[("method", is_string), ("payload", is_list_u8)])
                && exact_results(&results, &[is_unit_string_result])
        }
        (World::Runner, "tick") => {
            params.is_empty() && exact_results(&results, &[is_unit_string_result])
        }
        (World::Runner, "state") | (World::Runner, "state-delta") => {
            params.is_empty() && exact_results(&results, &[is_list_u8])
        }
        (World::Runner, "process-event") => {
            exact_params(&params, &[("event", is_proc_event)])
                && exact_results(&results, &[is_unit_string_result])
        }
        (World::Runner, "query") => {
            exact_params(&params, &[("method", is_string), ("payload", is_list_u8)])
                && exact_results(&results, &[is_list_u8_string_result])
        }
        (World::Viewer, "render") => {
            exact_params(&params, &[("env", is_render_env)])
                && exact_results(&results, &[is_list_u8])
        }
        (World::Viewer, "handle") => {
            exact_params(&params, &[("event", is_list_u8)])
                && exact_results(&results, &[is_action_list_string_result])
        }
        (World::Viewer, "settings-changed") => {
            params.is_empty() && exact_results(&results, &[is_unit_string_result])
        }
        (World::Viewer, "query-result") => {
            exact_params(
                &params,
                &[("method", is_string), ("response", is_option_list_u8)],
            ) && exact_results(&results, &[is_unit_string_result])
        }
        _ => false,
    }
}

pub(crate) fn import_signature_valid(interface: &str, name: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    !func.async_()
        && match (interface, name) {
            ("process-host", "spawn") => {
                exact_params(&params, &[("template", is_string), ("size", is_size)])
                    && exact_results(&results, &[is_proc_ref_proc_error_result])
            }
            ("process-host", "write") => {
                exact_params(&params, &[("proc", is_proc_ref), ("bytes", is_list_u8)])
                    && exact_results(&results, &[is_unit_proc_error_result])
            }
            ("process-host", "resize") => {
                exact_params(&params, &[("proc", is_proc_ref), ("size", is_size)])
                    && exact_results(&results, &[is_unit_proc_error_result])
            }
            ("process-host", "signal") => {
                exact_params(&params, &[("proc", is_proc_ref), ("signal", is_signal)])
                    && exact_results(&results, &[is_unit_proc_error_result])
            }
            ("process-host", "finish") => {
                params.is_empty() && exact_results(&results, &[is_unit_proc_error_result])
            }
            ("settings-host", "settings-snapshot") => {
                params.is_empty() && exact_results(&results, &[is_list_u8])
            }
            ("effects-host", "effect") | ("query-host", "query") => {
                exact_params(&params, &[("method", is_string), ("payload", is_list_u8)])
                    && exact_results(&results, &[is_unit_string_result])
            }
            ("fs-host", "read-dir") => {
                exact_params(&params, &[("path", is_string)])
                    && exact_results(&results, &[is_dir_listing_fs_error_result])
            }
            ("fs-host", "stat") => {
                exact_params(&params, &[("path", is_string)])
                    && exact_results(&results, &[is_entry_fs_error_result])
            }
            ("fs-host", "read-text") => {
                exact_params(&params, &[("path", is_string)])
                    && exact_results(&results, &[is_string_fs_error_result])
            }
            _ => false,
        }
}

pub(crate) fn import_signature_valid_v1_3(
    interface: &str,
    name: &str,
    func: &ComponentFunc,
) -> bool {
    if matches!(
        interface,
        "process-host" | "settings-host" | "effects-host" | "query-host"
    ) {
        return import_signature_valid(interface, name, func);
    }
    if !func.async_() {
        return false;
    }
    match interface {
        "fs-async-host" => fs_async_import_signature(name, func),
        "net-host" => net_import_signature(name, func),
        _ => false,
    }
}

pub(crate) fn import_signature_valid_v1_4(
    interface: &str,
    name: &str,
    func: &ComponentFunc,
) -> bool {
    if interface == "timer-host" {
        return timer_import_signature(name, func);
    }
    if interface == "fs-async-host" {
        return func.async_() && fs_async_import_signature_v1_4(name, func);
    }
    import_signature_valid_v1_3(interface, name, func)
}

mod async_host;
mod types_legacy;

use async_host::{
    fs_async_import_signature, fs_async_import_signature_v1_4, net_import_signature,
    timer_import_signature,
};
pub(crate) use types_legacy::is_type_only_instance;
use types_legacy::*;

pub(crate) fn exact_params(params: &[(&str, Type)], expected: &[(&str, TypePredicate)]) -> bool {
    params.len() == expected.len()
        && params
            .iter()
            .zip(expected)
            .all(|((name, ty), (expected_name, predicate))| {
                *name == *expected_name && predicate(ty)
            })
}

pub(crate) fn exact_results(results: &[Type], expected: &[TypePredicate]) -> bool {
    results.len() == expected.len()
        && results
            .iter()
            .zip(expected)
            .all(|(ty, predicate)| predicate(ty))
}
