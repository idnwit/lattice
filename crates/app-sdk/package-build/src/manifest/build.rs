//! Authored manifest field conversion into validated declarations.

use std::collections::BTreeMap;

use lattice_app_package::{
    CapabilityDecl, InstanceMode, Manifest, Runner, SettingDecl, SettingScope, SettingType,
    SettingValue, SpawnTemplate, canonicalize_resource, canonicalize_target,
};
use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, ResourceLevel, TIMER_DEFAULT_MAX_ACTIVE,
    TIMER_MIN_INTERVAL_FLOOR_MS, TimerPolicy,
};
use serde::Deserialize;
use toml::Value;

use crate::error::BuildError;

pub(super) fn build_manifest(
    authored: Authored,
    supports_v1_3: bool,
    supports_v1_4: bool,
) -> Result<Manifest, BuildError> {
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
    let capabilities = build_capabilities(authored.capabilities, supports_v1_3, supports_v1_4)?;
    let (runner, tick_interval_ms) = authored.runner.into_parts()?;
    if tick_interval_ms.is_some() && !supports_v1_4 {
        return Err(BuildError::InvalidField);
    }
    if supports_v1_4 {
        Ok(Manifest::try_new_v1_4(
            authored.id,
            &authored.version,
            &authored.api,
            authored.instance_mode.into(),
            runner,
            extensions,
            spawn,
            settings,
            queries,
            capabilities,
            tick_interval_ms,
        )?)
    } else {
        Ok(Manifest::try_new_with_declarations(
            authored.id,
            &authored.version,
            &authored.api,
            authored.instance_mode.into(),
            runner,
            extensions,
            spawn,
            settings,
            queries,
            capabilities,
        )?)
    }
}

fn build_capabilities(
    entries: Vec<AuthoredCapability>,
    supports_v1_3: bool,
    supports_v1_4: bool,
) -> Result<Vec<CapabilityDecl>, BuildError> {
    let mut capabilities = Vec::with_capacity(entries.len());
    for entry in entries {
        let capability = if entry.name == "timer" {
            if !supports_v1_4 {
                return Err(BuildError::InvalidField);
            }
            build_timer_capability(entry)?
        } else if supports_v1_3 {
            build_v1_3_capability(entry)?
        } else {
            build_v1_2_capability(entry)?
        };
        capabilities.push(capability);
    }
    capabilities.sort_by(|left, right| left.name().cmp(right.name()));
    Ok(capabilities)
}

fn build_timer_capability(entry: AuthoredCapability) -> Result<CapabilityDecl, BuildError> {
    if !entry.resources.is_empty() {
        return Err(BuildError::InvalidField);
    }
    let min_interval_ms = entry.min_interval_ms.unwrap_or(TIMER_MIN_INTERVAL_FLOOR_MS);
    let max_active = entry.max_active.unwrap_or(TIMER_DEFAULT_MAX_ACTIVE);
    let policy =
        TimerPolicy::try_new(min_interval_ms, max_active).map_err(|_| BuildError::InvalidField)?;
    CapabilityDecl::timer(policy).map_err(Into::into)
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
pub(super) struct Authored {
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

/// One `[[capabilities]]` entry (MF-32, MF-39, MF-61).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredCapability {
    name: String,
    #[serde(default)]
    resources: Vec<AuthoredResource>,
    min_interval_ms: Option<u64>,
    max_active: Option<u32>,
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

/// TOML spelling of `runner`: either `"wasm"` / `"none"` or the 1.4.0
/// `[runner]` table with optional `tick_interval_ms` (MF-65).
#[derive(Deserialize)]
#[serde(untagged)]
enum AuthoredRunner {
    Kind(AuthoredRunnerKind),
    Table { tick_interval_ms: Option<u64> },
}

/// String spelling of `runner`.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AuthoredRunnerKind {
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

impl AuthoredRunner {
    fn into_parts(self) -> Result<(Runner, Option<u64>), BuildError> {
        match self {
            Self::Kind(AuthoredRunnerKind::Wasm) => Ok((Runner::Wasm, None)),
            Self::Kind(AuthoredRunnerKind::None) => Ok((Runner::None, None)),
            Self::Table { tick_interval_ms } => {
                if tick_interval_ms.is_some_and(|ms| ms < TIMER_MIN_INTERVAL_FLOOR_MS) {
                    return Err(BuildError::InvalidField);
                }
                Ok((Runner::Wasm, tick_interval_ms))
            }
        }
    }
}
