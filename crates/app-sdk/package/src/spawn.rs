//! Spawn template manifest records and PR-41 through PR-43 validation.

use lattice_wasm_runtime::{
    MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS, MAX_SPAWN_ENV_BYTES, MAX_SPAWN_ENV_VARS,
    MAX_SPAWN_NAME_BYTES, MAX_SPAWN_TEMPLATES,
};
use serde::{Deserialize, Serialize};

use crate::error::PackageError;

/// Authored `[[spawn]]` template record of PR-41.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnTemplate {
    name: String,
    argv: Vec<String>,
    env: Vec<String>,
}

impl SpawnTemplate {
    /// Creates one template after validating PR-41 through PR-43 rules.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidSpawnTemplate`] or
    /// [`PackageError::InvalidSpawnEnv`].
    pub fn try_new(
        name: String,
        argv: Vec<String>,
        env: Vec<String>,
    ) -> Result<Self, PackageError> {
        let template = Self { name, argv, env };
        validate_spawn_template(&template)?;
        Ok(template)
    }

    /// The template name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The fixed argv entries.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// The `NAME=VALUE` environment entries.
    pub fn env(&self) -> &[String] {
        &self.env
    }

    #[cfg(test)]
    pub(crate) const fn unchecked(name: String, argv: Vec<String>, env: Vec<String>) -> Self {
        Self { name, argv, env }
    }
}

/// Validates the whole spawn template list in MF validation-table order.
///
/// # Errors
///
/// [`PackageError::InvalidSpawnTemplate`], [`PackageError::InvalidSpawnEnv`],
/// [`PackageError::UnsortedSpawnTemplates`], or
/// [`PackageError::DuplicateSpawnTemplate`].
pub fn validate_spawn_templates(templates: &[SpawnTemplate]) -> Result<(), PackageError> {
    validate_spawn_rules(templates)?;
    validate_spawn_order(templates)
}

/// Validates only the PR-41 through PR-43 template rules.
///
/// # Errors
///
/// [`PackageError::InvalidSpawnTemplate`] or [`PackageError::InvalidSpawnEnv`].
pub fn validate_spawn_rules(templates: &[SpawnTemplate]) -> Result<(), PackageError> {
    if templates.len() > MAX_SPAWN_TEMPLATES {
        return Err(PackageError::InvalidSpawnTemplate);
    }
    for template in templates {
        validate_spawn_template(template)?;
    }
    Ok(())
}

/// Validates MF-24 byte-wise name order and uniqueness.
///
/// # Errors
///
/// [`PackageError::UnsortedSpawnTemplates`] or
/// [`PackageError::DuplicateSpawnTemplate`].
pub fn validate_spawn_order(templates: &[SpawnTemplate]) -> Result<(), PackageError> {
    if !templates
        .windows(2)
        .all(|pair| pair[0].name() <= pair[1].name())
    {
        return Err(PackageError::UnsortedSpawnTemplates);
    }
    if templates
        .windows(2)
        .any(|pair| pair[0].name() == pair[1].name())
    {
        return Err(PackageError::DuplicateSpawnTemplate);
    }
    Ok(())
}

fn validate_spawn_template(template: &SpawnTemplate) -> Result<(), PackageError> {
    validate_name(&template.name)?;
    validate_argv(&template.argv)?;
    validate_env(&template.env)?;
    Ok(())
}

fn validate_name(name: &str) -> Result<(), PackageError> {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return Err(PackageError::InvalidSpawnTemplate);
    };
    if name.len() > MAX_SPAWN_NAME_BYTES || !first.is_ascii_lowercase() {
        return Err(PackageError::InvalidSpawnTemplate);
    }
    if bytes.any(|byte| !byte.is_ascii_lowercase() && !byte.is_ascii_digit() && byte != b'_') {
        return Err(PackageError::InvalidSpawnTemplate);
    }
    Ok(())
}

fn validate_argv(argv: &[String]) -> Result<(), PackageError> {
    if argv.is_empty() || argv.len() > MAX_SPAWN_ARGS {
        return Err(PackageError::InvalidSpawnTemplate);
    }
    for arg in argv {
        if arg.len() > MAX_SPAWN_ARG_BYTES || arg.contains("{port.") {
            return Err(PackageError::InvalidSpawnTemplate);
        }
    }
    Ok(())
}

fn validate_env(env: &[String]) -> Result<(), PackageError> {
    if env.len() > MAX_SPAWN_ENV_VARS {
        return Err(PackageError::InvalidSpawnEnv);
    }
    let mut previous: Option<&str> = None;
    for entry in env {
        let (name, value) = parse_env_entry(entry)?;
        if previous.is_some_and(|prev| prev >= name) {
            return Err(PackageError::InvalidSpawnEnv);
        }
        if value.contains("{port.") {
            return Err(PackageError::InvalidSpawnEnv);
        }
        previous = Some(name);
    }
    Ok(())
}

fn parse_env_entry(entry: &str) -> Result<(&str, &str), PackageError> {
    if entry.len() > MAX_SPAWN_ENV_BYTES {
        return Err(PackageError::InvalidSpawnEnv);
    }
    let Some((name, value)) = entry.split_once('=') else {
        return Err(PackageError::InvalidSpawnEnv);
    };
    if name.is_empty() || is_reserved_env(name) || !valid_env_name(name) {
        return Err(PackageError::InvalidSpawnEnv);
    }
    Ok((name, value))
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn is_reserved_env(name: &str) -> bool {
    name == "SHELL" || name == "TERM" || name == "COLORTERM" || name.starts_with("LATTICE_")
}
