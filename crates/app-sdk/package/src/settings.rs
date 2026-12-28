//! Setting declaration manifest records and ST-7 through ST-33 validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::PackageError;

/// Setting value kinds of ST-29; variant order is canonical.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SettingType {
    /// Boolean.
    Bool,
    /// Integer with optional inclusive bounds.
    Int,
    /// One string from `values`.
    Enum,
    /// String with optional whole-value pattern.
    String,
    /// Path value.
    Path,
    /// String list.
    ListString,
    /// String map.
    MapStringString,
}

impl SettingType {
    /// Canonical variant name used by authored TOML.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Enum => "enum",
            Self::String => "string",
            Self::Path => "path",
            Self::ListString => "list_string",
            Self::MapStringString => "map_string_string",
        }
    }

    /// Parses one canonical authored TOML type spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bool" => Some(Self::Bool),
            "int" => Some(Self::Int),
            "enum" => Some(Self::Enum),
            "string" => Some(Self::String),
            "path" => Some(Self::Path),
            "list_string" => Some(Self::ListString),
            "map_string_string" => Some(Self::MapStringString),
            _ => None,
        }
    }
}

/// Setting scopes of ST-29; variant order is canonical.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SettingScope {
    /// Local to one deck.
    Device,
    /// Shared by the user's decks.
    User,
    /// Platform-only; apps may not declare it (ST-25).
    Worker,
}

impl SettingScope {
    /// Canonical authored TOML spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::User => "user",
            Self::Worker => "worker",
        }
    }

    /// Parses one canonical authored TOML scope spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "device" => Some(Self::Device),
            "user" => Some(Self::User),
            "worker" => Some(Self::Worker),
            _ => None,
        }
    }
}

/// Setting values of ST-29; variant order is canonical and append-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingValue {
    /// Boolean value.
    Bool(bool),
    /// Integer value.
    Int(i64),
    /// Text value used by enum, string, and path settings.
    Text(String),
    /// String list value.
    List(Vec<String>),
    /// String map value.
    Map(BTreeMap<String, String>),
    /// Unset value used only when `optional = true` (ST-11).
    Unset,
}

/// One settings schema declaration of ST-28; canonical field order is exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingDecl {
    name: String,
    #[serde(rename = "type")]
    ty: SettingType,
    default: SettingValue,
    scope: SettingScope,
    title: String,
    description: String,
    min: Option<i64>,
    max: Option<i64>,
    values: Vec<String>,
    pattern: Option<String>,
    optional: bool,
}

impl SettingDecl {
    /// Creates one validated settings declaration (ST-28 through ST-33).
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidSettingSchema`],
    /// [`PackageError::InvalidSettingDefault`], or
    /// [`PackageError::SettingScopeNotAllowed`].
    #[expect(
        clippy::too_many_arguments,
        reason = "the canonical SettingDecl record has eleven fields in ST-28 order"
    )]
    pub fn try_new(
        name: String,
        ty: SettingType,
        default: SettingValue,
        scope: SettingScope,
        title: String,
        description: String,
        min: Option<i64>,
        max: Option<i64>,
        values: Vec<String>,
        pattern: Option<String>,
        optional: bool,
    ) -> Result<Self, PackageError> {
        let setting = Self {
            name,
            ty,
            default,
            scope,
            title,
            description,
            min,
            max,
            values,
            pattern,
            optional,
        };
        validate::validate_setting(&setting)?;
        Ok(setting)
    }

    /// The setting name (ST-7, ST-8).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The setting type.
    pub const fn setting_type(&self) -> SettingType {
        self.ty
    }

    /// The schema default value.
    pub const fn default_value(&self) -> &SettingValue {
        &self.default
    }

    /// The setting scope.
    pub const fn setting_scope(&self) -> SettingScope {
        self.scope
    }

    /// The human title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The human description.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// The inclusive integer minimum.
    pub const fn min(&self) -> Option<i64> {
        self.min
    }

    /// The inclusive integer maximum.
    pub const fn max(&self) -> Option<i64> {
        self.max
    }

    /// The enum values.
    pub fn values(&self) -> &[String] {
        &self.values
    }

    /// The whole-value string pattern.
    pub fn pattern(&self) -> Option<&str> {
        self.pattern.as_deref()
    }

    /// Whether unset is allowed.
    pub const fn optional(&self) -> bool {
        self.optional
    }

    /// Whether `value` is valid for this setting (ST-34).
    pub fn accepts(&self, value: &SettingValue) -> bool {
        validate::accepts(self, value)
    }

    #[cfg(test)]
    #[expect(
        clippy::too_many_arguments,
        reason = "test-only raw constructor mirrors the eleven ST-28 fields"
    )]
    pub(crate) const fn unchecked(
        name: String,
        ty: SettingType,
        default: SettingValue,
        scope: SettingScope,
        title: String,
        description: String,
        min: Option<i64>,
        max: Option<i64>,
        values: Vec<String>,
        pattern: Option<String>,
        optional: bool,
    ) -> Self {
        Self {
            name,
            ty,
            default,
            scope,
            title,
            description,
            min,
            max,
            values,
            pattern,
            optional,
        }
    }
}

mod snapshot;
mod validate;
pub use snapshot::{SettingEntry, SettingsSnapshot};
pub use validate::{validate_setting_order, validate_setting_rules, validate_settings};
