//! Authored TOML manifest conversion of PP-35 and MF-1 through MF-31.

use std::collections::BTreeMap;

use lattice_app_package::{
    InstanceMode, Manifest, Runner, SettingDecl, SettingScope, SettingType, SettingValue,
    SpawnTemplate, api_supports_capabilities,
};
use serde::Deserialize;
use toml::{Table, Value};

use crate::error::BuildError;

/// Top-level keys of the MF field table (MF-1).
const FIELDS: [&str; 8] = [
    "id",
    "version",
    "api",
    "instance_mode",
    "runner",
    "extensions",
    "spawn",
    "settings",
];
/// Top-level capability keys with version-dependent acceptance.
const VERSIONED_KEYS: [&str; 1] = ["queries"];
/// Top-level sections always invalid in 1.x (MF-26).
const ALWAYS_INVALID_SECTIONS: [&str; 2] = ["ports", "permissions"];
/// All capability section names for MF-15.
const CAPABILITY_SECTIONS: [&str; 5] = ["spawn", "settings", "queries", "ports", "permissions"];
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
    let supports_capabilities = table
        .get("api")
        .and_then(Value::as_str)
        .is_some_and(api_supports_capabilities);
    check_capability_sections(&table, supports_capabilities)?;
    check_section_fields(&table)?;
    let authored: Authored = table.try_into().map_err(|_| BuildError::InvalidField)?;
    build_manifest(authored)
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

fn check_capability_sections(table: &Table, supports: bool) -> Result<(), BuildError> {
    let invalid = ALWAYS_INVALID_SECTIONS
        .iter()
        .any(|key| table.contains_key(*key))
        || (!supports
            && CAPABILITY_SECTIONS
                .iter()
                .any(|key| table.contains_key(*key)));
    if invalid {
        return Err(BuildError::CapabilitySection);
    }
    Ok(())
}

fn check_section_fields(table: &Table) -> Result<(), BuildError> {
    if let Some(Value::Array(entries)) = table.get("spawn") {
        for entry in entries {
            if let Value::Table(entry) = entry
                && entry
                    .keys()
                    .any(|key| !SPAWN_FIELDS.contains(&key.as_str()))
            {
                return Err(BuildError::UnknownField);
            }
        }
    }
    if let Some(Value::Table(settings)) = table.get("settings") {
        for value in settings.values() {
            if let Value::Table(setting) = value
                && setting
                    .keys()
                    .any(|key| !SETTING_FIELDS.contains(&key.as_str()))
            {
                return Err(BuildError::UnknownField);
            }
        }
    }
    Ok(())
}

fn build_manifest(authored: Authored) -> Result<Manifest, BuildError> {
    let mut extensions: Vec<String> = authored
        .extensions
        .into_iter()
        .map(|entry| entry.point)
        .collect();
    extensions.sort();
    let spawn = build_spawn_templates(authored.spawn)?;
    let settings = build_settings(authored.settings)?;
    let mut queries = authored.queries;
    queries.sort();
    Ok(Manifest::try_new_with_capabilities(
        authored.id,
        &authored.version,
        &authored.api,
        authored.instance_mode.into(),
        authored.runner.into(),
        extensions,
        spawn,
        settings,
        queries,
    )?)
}

fn build_spawn_templates(entries: Vec<AuthoredSpawn>) -> Result<Vec<SpawnTemplate>, BuildError> {
    let mut templates = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut env = entry.env;
        env.sort_by(|left, right| env_name(left).cmp(env_name(right)));
        templates.push(SpawnTemplate::try_new(entry.name, entry.argv, env)?);
    }
    templates.sort_by(|left, right| left.name().cmp(right.name()));
    Ok(templates)
}

fn env_name(entry: &str) -> &str {
    entry.split_once('=').map_or(entry, |(name, _)| name)
}

fn build_settings(
    entries: BTreeMap<String, AuthoredSetting>,
) -> Result<Vec<SettingDecl>, BuildError> {
    let mut settings = Vec::with_capacity(entries.len());
    for (name, entry) in entries {
        settings.push(build_setting(name, entry)?);
    }
    settings.sort_by(|left, right| left.name().cmp(right.name()));
    Ok(settings)
}

fn build_setting(name: String, entry: AuthoredSetting) -> Result<SettingDecl, BuildError> {
    let ty = SettingType::from_name(&entry.kind).ok_or(BuildError::InvalidField)?;
    let scope = SettingScope::from_name(&entry.scope).ok_or(BuildError::InvalidField)?;
    let default = match entry.default {
        Some(value) => convert_default(ty, value)?,
        None if entry.optional => SettingValue::Unset,
        None => return Err(BuildError::InvalidField),
    };
    Ok(SettingDecl::try_new(
        name,
        ty,
        default,
        scope,
        entry.title,
        entry.description,
        entry.min,
        entry.max,
        entry.values,
        entry.pattern,
        entry.optional,
    )?)
}

fn convert_default(ty: SettingType, value: Value) -> Result<SettingValue, BuildError> {
    let value = match (ty, value) {
        (SettingType::Bool, Value::Boolean(flag)) => SettingValue::Bool(flag),
        (SettingType::Int, Value::Integer(number)) => SettingValue::Int(number),
        (SettingType::Enum | SettingType::String | SettingType::Path, Value::String(text)) => {
            SettingValue::Text(text)
        }
        (SettingType::ListString, Value::Array(items)) => SettingValue::List(
            items
                .into_iter()
                .map(string_value)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        (SettingType::MapStringString, Value::Table(items)) => SettingValue::Map(
            items
                .into_iter()
                .map(|(key, value)| Ok((key, string_value(value)?)))
                .collect::<Result<BTreeMap<_, _>, BuildError>>()?,
        ),
        _ => return Err(BuildError::InvalidField),
    };
    Ok(value)
}

fn string_value(value: Value) -> Result<String, BuildError> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(BuildError::InvalidField),
    }
}

/// The authored manifest fields with their TOML types (MF-12).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authored {
    id: String,
    version: String,
    api: String,
    #[serde(default)]
    instance_mode: AuthoredMode,
    runner: AuthoredRunner,
    #[serde(default)]
    extensions: Vec<AuthoredExtension>,
    #[serde(default)]
    spawn: Vec<AuthoredSpawn>,
    #[serde(default)]
    settings: BTreeMap<String, AuthoredSetting>,
    #[serde(default)]
    queries: Vec<String>,
}

/// One `[[extensions]]` entry (MF-11).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredExtension {
    point: String,
}

/// One `[[spawn]]` template entry (PR-41).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredSpawn {
    name: String,
    argv: Vec<String>,
    #[serde(default)]
    env: Vec<String>,
}

/// One `[settings.<name>]` schema entry (ST-9, ST-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredSetting {
    #[serde(rename = "type")]
    kind: String,
    default: Option<Value>,
    scope: String,
    title: String,
    description: String,
    min: Option<i64>,
    max: Option<i64>,
    #[serde(default)]
    values: Vec<String>,
    pattern: Option<String>,
    #[serde(default)]
    optional: bool,
}

/// TOML spelling of `instance_mode`; the default is IM-2 `pane` (MF-13).
#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AuthoredMode {
    #[default]
    Pane,
    Project,
    Worker,
}

/// TOML spelling of `runner`.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AuthoredRunner {
    Wasm,
    None,
}

impl From<AuthoredMode> for InstanceMode {
    fn from(mode: AuthoredMode) -> Self {
        match mode {
            AuthoredMode::Pane => Self::Pane,
            AuthoredMode::Project => Self::Project,
            AuthoredMode::Worker => Self::Worker,
        }
    }
}

impl From<AuthoredRunner> for Runner {
    fn from(runner: AuthoredRunner) -> Self {
        match runner {
            AuthoredRunner::Wasm => Self::Wasm,
            AuthoredRunner::None => Self::None,
        }
    }
}
