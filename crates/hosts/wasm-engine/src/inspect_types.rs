//! Structural component-type predicates shared by 1.0.0 and 1.1.0
//! inspection, including the typed process capability records.

use wasmtime::component::types::ComponentItem;
use wasmtime::component::types::{ComponentFunc, Record, Type};

use lattice_wasm_runtime::World;

type TypePredicate = fn(&Type) -> bool;

pub(crate) fn signature_valid(world: World, export: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    !func.async_()
        && match (world, export) {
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

fn is_string(ty: &Type) -> bool {
    matches!(ty, Type::String)
}

fn is_u8(ty: &Type) -> bool {
    matches!(ty, Type::U8)
}

fn is_u16(ty: &Type) -> bool {
    matches!(ty, Type::U16)
}

fn is_s32(ty: &Type) -> bool {
    matches!(ty, Type::S32)
}

fn is_u64(ty: &Type) -> bool {
    matches!(ty, Type::U64)
}

fn is_list_u8(ty: &Type) -> bool {
    match ty {
        Type::List(list) => is_u8(&list.ty()),
        _ => false,
    }
}

fn is_option_string(ty: &Type) -> bool {
    match ty {
        Type::Option(option) => is_string(&option.ty()),
        _ => false,
    }
}

fn is_option_list_u8(ty: &Type) -> bool {
    match ty {
        Type::Option(option) => is_list_u8(&option.ty()),
        _ => false,
    }
}

fn is_s64(ty: &Type) -> bool {
    matches!(ty, Type::S64)
}

fn is_bool(ty: &Type) -> bool {
    matches!(ty, Type::Bool)
}

fn is_entry_kind(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["file", "dir", "symlink"]
        }
        _ => false,
    }
}

fn is_entry(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(
            record,
            &[
                ("name", is_string),
                ("kind", is_entry_kind),
                ("size", is_u64),
                ("mtime", is_s64),
                ("etag", is_option_string),
            ],
        ),
        _ => false,
    }
}

fn is_dir_listing(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(
            record,
            &[("entries", is_entry_list), ("truncated", is_bool)],
        ),
        _ => false,
    }
}

fn is_entry_list(ty: &Type) -> bool {
    match ty {
        Type::List(list) => is_entry(&list.ty()),
        _ => false,
    }
}

fn is_fs_error(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["not-found", "denied", "too-large", "io"]
        }
        _ => false,
    }
}

fn is_dir_listing_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_dir_listing(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

fn is_entry_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_entry(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

fn is_string_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_string(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

fn is_unit_string_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_string(&error))
        }
        _ => false,
    }
}

fn is_unit_proc_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_proc_error(&error))
        }
        _ => false,
    }
}

fn is_proc_ref_proc_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_proc_ref(&ok))
                && result.err().is_some_and(|error| is_proc_error(&error))
        }
        _ => false,
    }
}

fn is_list_u8_string_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_list_u8(&ok))
                && result.err().is_some_and(|error| is_string(&error))
        }
        _ => false,
    }
}

fn is_action_list_string_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| match &ok {
                Type::List(list) => is_action(&list.ty()),
                _ => false,
            }) && result.err().is_some_and(|error| is_string(&error))
        }
        _ => false,
    }
}

fn is_render_env(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(
            record,
            &[
                ("instance", is_string),
                ("project", is_option_string),
                ("focused-instance", is_option_string),
                ("focused-project", is_option_string),
            ],
        ),
        _ => false,
    }
}

fn is_action(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("method", is_string), ("payload", is_list_u8)])
        }
        _ => false,
    }
}

fn is_proc_ref(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("proc", is_u64), ("epoch", is_u64)]),
        _ => false,
    }
}

fn is_size(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("cols", is_u16), ("rows", is_u16)]),
        _ => false,
    }
}

fn is_signal(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names
                == [
                    "hup", "int", "term", "kill", "quit", "usr1", "usr2", "cont", "stop",
                ]
        }
        _ => false,
    }
}

fn is_exit_status(ty: &Type) -> bool {
    match ty {
        Type::Variant(variant) => {
            let cases: Vec<(&str, Option<Type>)> =
                variant.cases().map(|case| (case.name, case.ty)).collect();
            cases.len() == 2
                && cases[0].0 == "code"
                && cases[0].1.as_ref().is_some_and(is_s32)
                && cases[1].0 == "signal"
                && cases[1].1.as_ref().is_some_and(is_s32)
        }
        _ => false,
    }
}

fn is_proc_error(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names
                == [
                    "no-grant",
                    "unknown-template",
                    "invalid-template",
                    "unknown-proc",
                    "stale-epoch",
                    "size-out-of-range",
                    "write-too-large",
                    "input-full",
                    "spawn-failed",
                    "limit-reached",
                    "closing",
                    "process-gone",
                ]
        }
        _ => false,
    }
}

fn is_proc_output(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("proc", is_proc_ref), ("bytes", is_list_u8)])
        }
        _ => false,
    }
}

fn is_proc_exit(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("proc", is_proc_ref), ("status", is_exit_status)])
        }
        _ => false,
    }
}

fn is_proc_resize(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("proc", is_proc_ref), ("size", is_size)]),
        _ => false,
    }
}

fn is_proc_event(ty: &Type) -> bool {
    match ty {
        Type::Variant(variant) => {
            let cases: Vec<(&str, Option<Type>)> =
                variant.cases().map(|case| (case.name, case.ty)).collect();
            cases.len() == 4
                && cases[0].0 == "output"
                && cases[0].1.as_ref().is_some_and(is_proc_output)
                && cases[1].0 == "exit"
                && cases[1].1.as_ref().is_some_and(is_proc_exit)
                && cases[2].0 == "resize"
                && cases[2].1.as_ref().is_some_and(is_proc_resize)
                && cases[3].0 == "gap"
                && cases[3].1.is_none()
        }
        _ => false,
    }
}

fn exact_record(record: &Record, expected: &[(&str, TypePredicate)]) -> bool {
    let fields = record.fields().collect::<Vec<_>>();
    fields.len() == expected.len()
        && fields
            .iter()
            .zip(expected)
            .all(|(field, (name, predicate))| field.name == *name && predicate(&field.ty))
}

pub(crate) fn is_type_only_instance(
    engine: &wasmtime::Engine,
    instance: &wasmtime::component::types::ComponentInstance,
) -> bool {
    let mut any = false;
    for (_, item) in instance.exports(engine) {
        if !matches!(item.ty, ComponentItem::Type(_)) {
            return false;
        }
        any = true;
    }
    any
}
