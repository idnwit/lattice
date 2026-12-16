//! Authored TOML manifest conversion of PP-35 and MF-1 through MF-31.

use std::collections::BTreeMap;

use lattice_app_package::{
    CapabilityDecl, InstanceMode, Manifest, Runner, SettingDecl, SettingScope, SettingType,
    SettingValue, SpawnTemplate, api_supports_async_capabilities, api_supports_capabilities,
    api_supports_declarations, canonicalize_resource, canonicalize_target,
};
use lattice_wasm_runtime::{AccessMode, CapabilityResource, ResourceLevel};
use serde::Deserialize;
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
    let authored: Authored = table.try_into().map_err(|_| BuildError::InvalidField)?;
    build_manifest(authored, supports_v1_3)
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
    check_entry_array_fields(table, "spawn", &SPAWN_FIELDS)?;
    check_entry_array_fields(table, "capabilities", &CAPABILITY_FIELDS)?;
    check_capability_resources(table)?;
    check_settings_fields(table)?;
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

fn build_manifest(authored: Authored, supports_v1_3: bool) -> Result<Manifest, BuildError> {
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
    let capabilities = build_capabilities(authored.capabilities, supports_v1_3)?;
    Ok(Manifest::try_new_with_declarations(
        authored.id,
        &authored.version,
        &authored.api,
        authored.instance_mode.into(),
        authored.runner.into(),
        extensions,
        spawn,
        settings,
        queries,
        capabilities,
    )?)
}

fn build_capabilities(
    entries: Vec<AuthoredCapability>,
    supports_v1_3: bool,
) -> Result<Vec<CapabilityDecl>, BuildError> {
    let mut capabilities = Vec::with_capacity(entries.len());
    for entry in entries {
        let capability = if supports_v1_3 {
            build_v1_3_capability(entry)?
        } else {
            build_v1_2_capability(entry)?
        };
        capabilities.push(capability);
    }
    capabilities.sort_by(|left, right| left.name().cmp(right.name()));
    Ok(capabilities)
}

fn build_v1_2_capability(entry: AuthoredCapability) -> Result<CapabilityDecl, BuildError> {
    let mut resources = Vec::with_capacity(entry.resources.len());
    for resource in entry.resources {
        let AuthoredResource::Legacy(text) = resource else {
            return Err(BuildError::InvalidField);
        };
        resources.push(canonicalize_resource(&text)?);
    }
    resources.sort();
    resources.dedup();
    CapabilityDecl::try_new_legacy(entry.name, resources).map_err(Into::into)
}

fn build_v1_3_capability(entry: AuthoredCapability) -> Result<CapabilityDecl, BuildError> {
    let mut resources = Vec::with_capacity(entry.resources.len());
    for resource in entry.resources {
        let AuthoredResource::Structured(resource) = resource else {
            return Err(BuildError::InvalidField);
        };
        let level = ResourceLevel::parse(&resource.level).ok_or(BuildError::InvalidField)?;
        let access = AccessMode::parse(&resource.access).ok_or(BuildError::InvalidField)?;
        let target = canonicalize_target(&entry.name, level, &resource.target)?;
        let structured = CapabilityResource::try_new(&entry.name, level, target, access)
            .map_err(|_| BuildError::Package(lattice_app_package::PackageError::InvalidResource))?;
        resources.push(structured);
    }
    resources.sort();
    resources.dedup();
    CapabilityDecl::try_new(entry.name, resources).map_err(Into::into)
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
    #[serde(default)]
    capabilities: Vec<AuthoredCapability>,
}

/// One `[[capabilities]]` entry (MF-32, MF-39).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredCapability {
    name: String,
    #[serde(default)]
    resources: Vec<AuthoredResource>,
}

/// One authored capability resource: legacy 1.2 string or 1.3 table (MF-41).
#[derive(Deserialize)]
#[serde(untagged)]
enum AuthoredResource {
    Legacy(String),
    Structured(AuthoredStructuredResource),
}

/// One 1.3 structured capability resource table (MF-41).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredStructuredResource {
    level: String,
    target: String,
    access: String,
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
