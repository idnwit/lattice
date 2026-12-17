//! Type predicates shared by legacy and 1.3 component inspection.

use wasmtime::component::types::ComponentItem;
use wasmtime::component::types::{Record, Type};

use super::TypePredicate;

pub(super) fn is_string(ty: &Type) -> bool {
    matches!(ty, Type::String)
}

pub(super) fn is_u8(ty: &Type) -> bool {
    matches!(ty, Type::U8)
}

pub(super) fn is_u16(ty: &Type) -> bool {
    matches!(ty, Type::U16)
}

pub(super) fn is_s32(ty: &Type) -> bool {
    matches!(ty, Type::S32)
}

pub(super) fn is_u64(ty: &Type) -> bool {
    matches!(ty, Type::U64)
}

pub(super) fn is_list_u8(ty: &Type) -> bool {
    match ty {
        Type::List(list) => is_u8(&list.ty()),
        _ => false,
    }
}

pub(super) fn is_option_string(ty: &Type) -> bool {
    match ty {
        Type::Option(option) => is_string(&option.ty()),
        _ => false,
    }
}

pub(super) fn is_option_list_u8(ty: &Type) -> bool {
    match ty {
        Type::Option(option) => is_list_u8(&option.ty()),
        _ => false,
    }
}

pub(super) fn is_s64(ty: &Type) -> bool {
    matches!(ty, Type::S64)
}

pub(super) fn is_bool(ty: &Type) -> bool {
    matches!(ty, Type::Bool)
}

pub(super) fn is_entry_kind(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["file", "dir", "symlink"]
        }
        _ => false,
    }
}

pub(super) fn is_entry(ty: &Type) -> bool {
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

pub(super) fn is_dir_listing(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(
            record,
            &[("entries", is_entry_list), ("truncated", is_bool)],
        ),
        _ => false,
    }
}

pub(super) fn is_entry_list(ty: &Type) -> bool {
    match ty {
        Type::List(list) => is_entry(&list.ty()),
        _ => false,
    }
}

pub(super) fn is_fs_error(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["not-found", "denied", "too-large", "io"]
        }
        _ => false,
    }
}

pub(super) fn is_dir_listing_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_dir_listing(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

pub(super) fn is_entry_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_entry(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

pub(super) fn is_string_fs_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_string(&ok))
                && result.err().is_some_and(|error| is_fs_error(&error))
        }
        _ => false,
    }
}

pub(super) fn is_unit_string_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_string(&error))
        }
        _ => false,
    }
}

pub(super) fn is_unit_proc_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_proc_error(&error))
        }
        _ => false,
    }
}

pub(super) fn is_proc_ref_proc_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_proc_ref(&ok))
                && result.err().is_some_and(|error| is_proc_error(&error))
        }
        _ => false,
    }
}

pub(super) fn is_list_u8_string_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|ok| is_list_u8(&ok))
                && result.err().is_some_and(|error| is_string(&error))
        }
        _ => false,
    }
}

pub(super) fn is_action_list_string_result(ty: &Type) -> bool {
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

pub(super) fn is_render_env(ty: &Type) -> bool {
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

pub(super) fn is_action(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("method", is_string), ("payload", is_list_u8)])
        }
        _ => false,
    }
}

pub(super) fn is_proc_ref(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("proc", is_u64), ("epoch", is_u64)]),
        _ => false,
    }
}

pub(super) fn is_size(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("cols", is_u16), ("rows", is_u16)]),
        _ => false,
    }
}

pub(super) fn is_signal(ty: &Type) -> bool {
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

pub(super) fn is_exit_status(ty: &Type) -> bool {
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

pub(super) fn is_proc_error(ty: &Type) -> bool {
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

pub(super) fn is_proc_output(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("proc", is_proc_ref), ("bytes", is_list_u8)])
        }
        _ => false,
    }
}

pub(super) fn is_proc_exit(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => {
            exact_record(record, &[("proc", is_proc_ref), ("status", is_exit_status)])
        }
        _ => false,
    }
}

pub(super) fn is_proc_resize(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("proc", is_proc_ref), ("size", is_size)]),
        _ => false,
    }
}

pub(super) fn is_proc_event(ty: &Type) -> bool {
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

pub(super) fn exact_record(record: &Record, expected: &[(&str, TypePredicate)]) -> bool {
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
