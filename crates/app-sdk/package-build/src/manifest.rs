//! Authored TOML manifest conversion of PP-35 and MF-1 through MF-15.

use lattice_app_package::{InstanceMode, Manifest, Runner};
use serde::Deserialize;
use toml::{Table, Value};

use crate::error::BuildError;

/// Top-level keys of the MF field table (MF-1).
const FIELDS: [&str; 6] = [
    "id",
    "version",
    "api",
    "instance_mode",
    "runner",
    "extensions",
];

/// Top-level sections of the MF invalid-section table (MF-15).
const CAPABILITY_SECTIONS: [&str; 4] = ["spawn", "settings", "ports", "permissions"];

/// Keys of one `[[extensions]]` entry, record `Extension` of MF-11.
const EXTENSION_FIELDS: [&str; 1] = ["point"];

/// Converts an authored TOML manifest into a validated [`Manifest`].
///
/// Checks run in MF validation-table order, and the first failure wins
/// (MF-19). An omitted `instance_mode` is written as `pane` (MF-13), and
/// extension points are sorted byte-wise before validation (MF-14).
///
/// # Errors
///
/// [`BuildError::Syntax`], [`BuildError::UnknownField`],
/// [`BuildError::CapabilitySection`], or [`BuildError::InvalidField`] for
/// the TOML text, then the first failed [`Manifest::try_new`] check as
/// [`BuildError::Package`].
pub fn manifest_from_toml(text: &str) -> Result<Manifest, BuildError> {
    let table: Table = text.parse().map_err(|_| BuildError::Syntax)?;
    check_field_set(&table)?;
    if CAPABILITY_SECTIONS
        .iter()
        .any(|key| table.contains_key(*key))
    {
        return Err(BuildError::CapabilitySection);
    }
    let authored: Authored = table.try_into().map_err(|_| BuildError::InvalidField)?;
    let mut points: Vec<String> = authored
        .extensions
        .into_iter()
        .map(|entry| entry.point)
        .collect();
    points.sort();
    Ok(Manifest::try_new(
        authored.id,
        &authored.version,
        &authored.api,
        authored.instance_mode.into(),
        authored.runner.into(),
        points,
    )?)
}

/// MF-1 field set: capability sections pass here and fail at MF-15.
fn check_field_set(table: &Table) -> Result<(), BuildError> {
    let known = |key: &String| {
        FIELDS.contains(&key.as_str()) || CAPABILITY_SECTIONS.contains(&key.as_str())
    };
    if !table.keys().all(known) {
        return Err(BuildError::UnknownField);
    }
    let Some(Value::Array(entries)) = table.get("extensions") else {
        return Ok(());
    };
    let extra_key = entries
        .iter()
        .filter_map(Value::as_table)
        .flat_map(Table::keys)
        .any(|key| !EXTENSION_FIELDS.contains(&key.as_str()));
    if extra_key {
        return Err(BuildError::UnknownField);
    }
    Ok(())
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
}

/// One `[[extensions]]` entry (MF-11).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoredExtension {
    point: String,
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
