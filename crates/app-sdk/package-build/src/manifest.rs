//! Authored TOML manifest conversion of PP-35 and MF-1 through MF-31.

use lattice_app_package::{
    Manifest, api_supports_async_capabilities, api_supports_capabilities,
    api_supports_declarations, api_supports_timer,
};
use toml::{Table, Value};

use crate::error::BuildError;

/// Top-level keys of the MF field table (MF-1).
const FIELDS: [&str; 9] = [
    "id",
    "version",
    "api",
    "instance_mode",
    "runner",
    "extensions",
    "spawn",
    "settings",
    "capabilities",
];
/// Top-level capability keys with version-dependent acceptance.
const VERSIONED_KEYS: [&str; 1] = ["queries"];
/// Top-level sections always invalid in 1.x (MF-26).
const ALWAYS_INVALID_SECTIONS: [&str; 2] = ["ports", "permissions"];
/// All capability section names for MF-15.
const CAPABILITY_SECTIONS: [&str; 6] = [
    "spawn",
    "settings",
    "queries",
    "capabilities",
    "ports",
    "permissions",
];
/// Keys of one `[[capabilities]]` entry (MF-32, MF-39).
const CAPABILITY_FIELDS: [&str; 2] = ["name", "resources"];
/// Keys of one 1.4 `timer` capability entry (MF-61, MF-64).
const TIMER_CAPABILITY_FIELDS: [&str; 3] = ["name", "min_interval_ms", "max_active"];
/// Keys of the 1.4 `[runner]` table (MF-65).
const RUNNER_TABLE_FIELDS: [&str; 1] = ["tick_interval_ms"];
/// Keys of one 1.3 structured resource table (MF-41).
const RESOURCE_FIELDS: [&str; 3] = ["level", "target", "access"];
/// Keys of one `[[extensions]]` entry, record `Extension` of MF-11.
const EXTENSION_FIELDS: [&str; 1] = ["point"];
/// Keys of one `[[spawn]]` entry (PR-41).
const SPAWN_FIELDS: [&str; 3] = ["name", "argv", "env"];
/// Keys of one `[settings.<name>]` entry (ST-9, ST-10).
const SETTING_FIELDS: [&str; 10] = [
    "type",
    "default",
    "scope",
    "title",
    "description",
    "min",
    "max",
    "values",
    "pattern",
    "optional",
];

/// Converts an authored TOML manifest into a validated [`Manifest`].
///
/// Checks run in MF validation-table order, and the first failure wins
/// (MF-19). An omitted `instance_mode` is written as `pane` (MF-13).
/// Extension points, spawn templates and env entries, settings, and queries
/// are sorted in the build step (MF-28).
///
/// # Errors
///
/// [`BuildError::Syntax`], [`BuildError::UnknownField`],
/// [`BuildError::CapabilitySection`], or [`BuildError::InvalidField`] for
/// the TOML text, then the first failed package contract check as
/// [`BuildError::Package`].
pub fn manifest_from_toml(text: &str) -> Result<Manifest, BuildError> {
    let table: Table = text.parse().map_err(|_| BuildError::Syntax)?;
    check_field_set(&table)?;
    let api = table.get("api").and_then(Value::as_str);
    let supports_capabilities = api.is_some_and(api_supports_capabilities);
    let supports_declarations = api.is_some_and(api_supports_declarations);
    check_capability_sections(&table, supports_capabilities, supports_declarations)?;
    check_section_fields(&table)?;
    let supports_v1_3 = api.is_some_and(api_supports_async_capabilities);
    let supports_v1_4 = api.is_some_and(api_supports_timer);
    if !supports_v1_4 && table.get("runner").is_some_and(Value::is_table) {
        return Err(BuildError::InvalidField);
    }
    let authored: Authored = table.try_into().map_err(|_| BuildError::InvalidField)?;
    build_manifest(authored, supports_v1_3, supports_v1_4)
}

/// MF-1 top-level field set; capability sections pass here to MF-15.
fn check_field_set(table: &Table) -> Result<(), BuildError> {
    let known = |key: &String| {
        FIELDS.contains(&key.as_str())
            || VERSIONED_KEYS.contains(&key.as_str())
            || CAPABILITY_SECTIONS.contains(&key.as_str())
    };
    if !table.keys().all(known) {
        return Err(BuildError::UnknownField);
    }
    if let Some(Value::Array(entries)) = table.get("extensions") {
        let extra = entries
            .iter()
            .filter_map(Value::as_table)
            .flat_map(Table::keys)
            .any(|key| !EXTENSION_FIELDS.contains(&key.as_str()));
        if extra {
            return Err(BuildError::UnknownField);
        }
    }
    Ok(())
}

fn check_capability_sections(
    table: &Table,
    supports_v1_1: bool,
    supports_v1_2: bool,
) -> Result<(), BuildError> {
    let invalid_v1_1 = ["spawn", "settings", "queries"]
        .iter()
        .any(|key| table.contains_key(*key));
    let invalid_v1_2 = table.contains_key("capabilities");
    let invalid = ALWAYS_INVALID_SECTIONS
        .iter()
        .any(|key| table.contains_key(*key))
        || (!supports_v1_1 && invalid_v1_1)
        || (!supports_v1_2 && invalid_v1_2);
    if invalid {
        return Err(BuildError::CapabilitySection);
    }
    Ok(())
}

fn check_section_fields(table: &Table) -> Result<(), BuildError> {
    check_runner_table_fields(table)?;
    check_entry_array_fields(table, "spawn", &SPAWN_FIELDS)?;
    check_capability_entry_fields(table)?;
    check_capability_resources(table)?;
    check_settings_fields(table)?;
    Ok(())
}

fn check_runner_table_fields(table: &Table) -> Result<(), BuildError> {
    let Some(Value::Table(runner)) = table.get("runner") else {
        return Ok(());
    };
    if runner
        .keys()
        .any(|key| !RUNNER_TABLE_FIELDS.contains(&key.as_str()))
    {
        return Err(BuildError::UnknownField);
    }
    Ok(())
}

fn check_capability_entry_fields(table: &Table) -> Result<(), BuildError> {
    let Some(Value::Array(entries)) = table.get("capabilities") else {
        return Ok(());
    };
    for entry in entries {
        let Value::Table(entry) = entry else {
            continue;
        };
        let is_timer = entry.get("name").and_then(Value::as_str) == Some("timer");
        let allowed = if is_timer {
            &TIMER_CAPABILITY_FIELDS[..]
        } else {
            &CAPABILITY_FIELDS[..]
        };
        if entry.keys().any(|field| !allowed.contains(&field.as_str())) {
            return Err(BuildError::UnknownField);
        }
    }
    Ok(())
}

fn check_capability_resources(table: &Table) -> Result<(), BuildError> {
    let Some(Value::Array(entries)) = table.get("capabilities") else {
        return Ok(());
    };
    for entry in entries {
        let Value::Table(entry) = entry else {
            continue;
        };
        let Some(Value::Array(resources)) = entry.get("resources") else {
            continue;
        };
        for resource in resources {
            let Value::Table(resource) = resource else {
                continue;
            };
            if resource
                .keys()
                .any(|key| !RESOURCE_FIELDS.contains(&key.as_str()))
            {
                return Err(BuildError::UnknownField);
            }
        }
    }
    Ok(())
}

fn check_settings_fields(table: &Table) -> Result<(), BuildError> {
    let Some(Value::Table(settings)) = table.get("settings") else {
        return Ok(());
    };
    for value in settings.values() {
        if let Value::Table(setting) = value
            && setting
                .keys()
                .any(|key| !SETTING_FIELDS.contains(&key.as_str()))
        {
            return Err(BuildError::UnknownField);
        }
    }
    Ok(())
}

fn check_entry_array_fields(table: &Table, key: &str, allowed: &[&str]) -> Result<(), BuildError> {
    let Some(Value::Array(entries)) = table.get(key) else {
        return Ok(());
    };
    for entry in entries {
        if let Value::Table(entry) = entry
            && entry.keys().any(|field| !allowed.contains(&field.as_str()))
        {
            return Err(BuildError::UnknownField);
        }
    }
    Ok(())
}

mod build;

use build::{Authored, build_manifest};
