//! Structural host-import signatures for the 1.3 async capabilities.

use wasmtime::component::types::{ComponentFunc, Type};

use super::types_legacy::*;
use super::{TypePredicate, exact_params, exact_results};

pub(super) fn fs_async_import_signature(name: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    match name {
        "open" => {
            exact_params(&params, &[("path", is_string), ("mode", is_open_mode)])
                && exact_results(&results, &[is_file_fs_error_result])
        }
        "stat" => {
            exact_params(&params, &[("path", is_string)])
                && exact_results(&results, &[is_entry_fs_error_v13_result])
        }
        "read-dir" => {
            exact_params(&params, &[("path", is_string)])
                && exact_results(&results, &[is_dir_listing_fs_v13_error_result])
        }
        "mkdir" => {
            exact_params(&params, &[("path", is_string), ("parents", is_bool)])
                && exact_results(&results, &[is_unit_fs_v13_error_result])
        }
        "rename" => {
            exact_params(
                &params,
                &[
                    ("from-path", is_string),
                    ("to-path", is_string),
                    ("overwrite", is_bool),
                ],
            ) && exact_results(&results, &[is_unit_fs_v13_error_result])
        }
        "remove" => {
            exact_params(
                &params,
                &[
                    ("path", is_string),
                    ("mode", is_remove_mode),
                    ("if-match", is_option_string),
                ],
            ) && exact_results(&results, &[is_unit_fs_v13_error_result])
        }
        "write-file" => {
            exact_params(
                &params,
                &[
                    ("path", is_string),
                    ("bytes", is_list_u8),
                    ("if-match", is_option_string),
                ],
            ) && exact_results(&results, &[is_string_fs_v13_error_result])
        }
        "read-text" => {
            exact_params(&params, &[("path", is_string)])
                && exact_results(&results, &[is_string_fs_v13_error_result])
        }
        _ => resource_method_signature(name, func),
    }
}

pub(super) fn fs_async_import_signature_v1_4(name: &str, func: &ComponentFunc) -> bool {
    if name != "statvfs" {
        return fs_async_import_signature(name, func);
    }
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    exact_params(&params, &[("path", is_string)])
        && exact_results(&results, &[is_fs_usage_fs_v13_error_result])
}

fn is_fs_usage(ty: &Type) -> bool {
    match ty {
        Type::Record(record) => exact_record(record, &[("total", is_u64), ("used", is_u64)]),
        _ => false,
    }
}

fn is_fs_usage_fs_v13_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_fs_usage, is_fs_error_v1_3)
}

pub(super) fn resource_method_signature(name: &str, func: &ComponentFunc) -> bool {
    if !name.ends_with("file.read")
        && !name.ends_with("file.write")
        && !name.ends_with("file.seek")
        && !name.ends_with("file.stat")
    {
        return false;
    }
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    let receiver = |ty: &Type| matches!(ty, Type::Borrow(_) | Type::Own(_));
    if name.ends_with("file.read") {
        params.len() == 2
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && params
                .get(1)
                .is_some_and(|(n, ty)| *n == "max-bytes" && is_u64(ty))
            && exact_results(&results, &[is_list_u8_fs_v13_error_result])
    } else if name.ends_with("file.write") {
        params.len() == 2
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && params
                .get(1)
                .is_some_and(|(n, ty)| *n == "bytes" && is_list_u8(ty))
            && exact_results(&results, &[is_u64_fs_v13_error_result])
    } else if name.ends_with("file.seek") {
        params.len() == 3
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && params
                .get(1)
                .is_some_and(|(n, ty)| *n == "offset" && is_s64(ty))
            && params
                .get(2)
                .is_some_and(|(n, ty)| *n == "whence" && is_seek_whence(ty))
            && exact_results(&results, &[is_u64_fs_v13_error_result])
    } else {
        params.len() == 1
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && exact_results(&results, &[is_entry_fs_error_v13_result])
    }
}

pub(super) fn net_import_signature(name: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    match name {
        "connect" => {
            exact_params(&params, &[("host", is_string), ("port", is_u16)])
                && exact_results(&results, &[is_stream_net_error_result])
        }
        _ => stream_method_signature(name, func),
    }
}

pub(super) fn stream_method_signature(name: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    let receiver = |ty: &Type| matches!(ty, Type::Borrow(_) | Type::Own(_));
    if name.ends_with("tcp-stream.read") {
        params.len() == 2
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && params
                .get(1)
                .is_some_and(|(n, ty)| *n == "max-bytes" && is_u64(ty))
            && exact_results(&results, &[is_list_u8_net_error_result])
    } else if name.ends_with("tcp-stream.write") {
        params.len() == 2
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && params
                .get(1)
                .is_some_and(|(n, ty)| *n == "bytes" && is_list_u8(ty))
            && exact_results(&results, &[is_u64_net_error_result])
    } else if name.ends_with("tcp-stream.shutdown") {
        params.len() == 1
            && params.first().is_some_and(|(_, ty)| receiver(ty))
            && exact_results(&results, &[is_unit_net_error_result])
    } else {
        false
    }
}

pub(super) fn is_open_mode(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["read", "write", "read-write"]
        }
        _ => false,
    }
}

pub(super) fn is_seek_whence(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["start", "current", "end"]
        }
        _ => false,
    }
}

pub(super) fn is_remove_mode(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["trash", "permanent"]
        }
        _ => false,
    }
}

pub(super) fn is_fs_error_v1_3(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names
                == [
                    "not-found",
                    "denied",
                    "too-large",
                    "io",
                    "exists",
                    "changed",
                    "not-empty",
                ]
        }
        _ => false,
    }
}

pub(super) fn is_net_error(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names
                == [
                    "denied",
                    "invalid-target",
                    "dns",
                    "connect-failed",
                    "closed",
                    "too-large",
                    "io",
                ]
        }
        _ => false,
    }
}

pub(super) fn is_file_resource(ty: &Type) -> bool {
    matches!(ty, Type::Own(_))
}

pub(super) fn is_result_with_ok_err(ty: &Type, ok: TypePredicate, err: TypePredicate) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_some_and(|value| ok(&value))
                && result.err().is_some_and(|value| err(&value))
        }
        _ => false,
    }
}

pub(super) fn is_file_fs_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_file_resource, is_fs_error_v1_3)
}

pub(super) fn is_entry_fs_error_v13_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_entry, is_fs_error_v1_3)
}

pub(super) fn is_dir_listing_fs_v13_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_dir_listing, is_fs_error_v1_3)
}

pub(super) fn is_unit_fs_v13_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_fs_error_v1_3(&error))
        }
        _ => false,
    }
}

pub(super) fn is_string_fs_v13_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_string, is_fs_error_v1_3)
}

pub(super) fn is_list_u8_fs_v13_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_list_u8, is_fs_error_v1_3)
}

pub(super) fn is_u64_fs_v13_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_u64, is_fs_error_v1_3)
}

pub(super) fn is_stream_resource(ty: &Type) -> bool {
    matches!(ty, Type::Own(_))
}

pub(super) fn is_stream_net_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_stream_resource, is_net_error)
}

pub(super) fn is_list_u8_net_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_list_u8, is_net_error)
}

pub(super) fn is_u64_net_error_result(ty: &Type) -> bool {
    is_result_with_ok_err(ty, is_u64, is_net_error)
}

pub(super) fn is_unit_net_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_net_error(&error))
        }
        _ => false,
    }
}

pub(super) fn timer_import_signature(name: &str, func: &ComponentFunc) -> bool {
    let params = func.params().collect::<Vec<_>>();
    let results = func.results().collect::<Vec<_>>();
    match name {
        "sleep" => {
            func.async_()
                && exact_params(&params, &[("duration-ms", is_u64)])
                && exact_results(&results, &[is_unit_timer_error_result])
        }
        "now-monotonic-ms" | "now-wall-ms" => {
            !func.async_() && params.is_empty() && exact_results(&results, &[is_u64])
        }
        _ => false,
    }
}

pub(super) fn is_timer_error(ty: &Type) -> bool {
    match ty {
        Type::Enum(enumeration) => {
            let names: Vec<&str> = enumeration.names().collect();
            names == ["denied", "invalid-duration", "limit-reached"]
        }
        _ => false,
    }
}

pub(super) fn is_unit_timer_error_result(ty: &Type) -> bool {
    match ty {
        Type::Result(result) => {
            result.ok().is_none() && result.err().is_some_and(|error| is_timer_error(&error))
        }
        _ => false,
    }
}
