//! Settings schema and order validation of ST-28 through ST-43 and MF-25.

use lattice_wasm_runtime::{MAX_SETTING_NAME_BYTES, MAX_SETTING_TEXT_BYTES, MAX_SETTING_VALUES};

use super::{SettingDecl, SettingScope, SettingType, SettingValue};
use crate::error::PackageError;
use crate::pattern;

/// Validates the whole settings declaration list in MF validation-table order.
///
/// # Errors
///
/// [`PackageError::InvalidSettingSchema`],
/// [`PackageError::InvalidSettingDefault`],
/// [`PackageError::SettingScopeNotAllowed`], [`PackageError::UnsortedSettings`],
/// or [`PackageError::DuplicateSetting`].
pub fn validate_settings(settings: &[SettingDecl]) -> Result<(), PackageError> {
    validate_setting_rules(settings)?;
    validate_setting_order(settings)
}

/// Validates only the ST-28 through ST-33 schema rules of each setting.
///
/// # Errors
///
/// [`PackageError::InvalidSettingSchema`],
/// [`PackageError::InvalidSettingDefault`], or
/// [`PackageError::SettingScopeNotAllowed`].
pub fn validate_setting_rules(settings: &[SettingDecl]) -> Result<(), PackageError> {
    for setting in settings {
        validate_setting(setting)?;
    }
    Ok(())
}

/// Validates MF-25 byte-wise name order and uniqueness.
///
/// # Errors
///
/// [`PackageError::UnsortedSettings`] or [`PackageError::DuplicateSetting`].
pub fn validate_setting_order(settings: &[SettingDecl]) -> Result<(), PackageError> {
    if !settings
        .windows(2)
        .all(|pair| pair[0].name() <= pair[1].name())
    {
        return Err(PackageError::UnsortedSettings);
    }
    if settings
        .windows(2)
        .any(|pair| pair[0].name() == pair[1].name())
    {
        return Err(PackageError::DuplicateSetting);
    }
    Ok(())
}

pub(super) fn validate_setting(setting: &SettingDecl) -> Result<(), PackageError> {
    validate_setting_header(setting)?;
    validate_setting_features(setting)?;
    validate_setting_default(setting)
}

fn validate_setting_header(setting: &SettingDecl) -> Result<(), PackageError> {
    if !valid_setting_name(&setting.name) {
        return Err(PackageError::InvalidSettingSchema);
    }
    if setting.title.len() > MAX_SETTING_TEXT_BYTES
        || setting.description.len() > MAX_SETTING_TEXT_BYTES
        || setting.values.len() > MAX_SETTING_VALUES
    {
        return Err(PackageError::InvalidSettingSchema);
    }
    if setting.scope == SettingScope::Worker {
        return Err(PackageError::SettingScopeNotAllowed);
    }
    Ok(())
}

pub(super) fn valid_setting_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    name.len() <= MAX_SETTING_NAME_BYTES
        && first.is_ascii_lowercase()
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn validate_setting_features(setting: &SettingDecl) -> Result<(), PackageError> {
    let has_bounds = setting.min.is_some() || setting.max.is_some();
    if let Some(pattern) = setting.pattern()
        && !pattern::is_valid(pattern)
    {
        return Err(PackageError::InvalidSettingSchema);
    }
    let has_pattern = setting.pattern.is_some();
    let has_values = !setting.values.is_empty();
    match setting.ty {
        SettingType::Int => {
            validate_bounds(setting)?;
            if has_pattern || has_values {
                return Err(PackageError::InvalidSettingSchema);
            }
        }
        SettingType::Enum => {
            if !has_values || has_bounds || has_pattern {
                return Err(PackageError::InvalidSettingSchema);
            }
        }
        SettingType::String => {
            if has_bounds || has_values {
                return Err(PackageError::InvalidSettingSchema);
            }
        }
        SettingType::Bool
        | SettingType::Path
        | SettingType::ListString
        | SettingType::MapStringString => {
            if has_bounds || has_values || has_pattern {
                return Err(PackageError::InvalidSettingSchema);
            }
        }
    }
    Ok(())
}

fn validate_bounds(setting: &SettingDecl) -> Result<(), PackageError> {
    if let (Some(min), Some(max)) = (setting.min, setting.max)
        && min > max
    {
        return Err(PackageError::InvalidSettingSchema);
    }
    Ok(())
}

fn validate_setting_default(setting: &SettingDecl) -> Result<(), PackageError> {
    if accepts(setting, &setting.default) {
        Ok(())
    } else {
        Err(PackageError::InvalidSettingDefault)
    }
}

/// Whether `value` is valid for `setting` (ST-11, ST-34).
pub(super) fn accepts(setting: &SettingDecl, value: &SettingValue) -> bool {
    match (value, setting.ty) {
        (SettingValue::Unset, _) => setting.optional,
        (SettingValue::Bool(_), SettingType::Bool) => true,
        (SettingValue::Int(value), SettingType::Int) => int_in_bounds(*value, setting),
        (SettingValue::Text(value), SettingType::Enum) => setting.values.iter().any(|v| v == value),
        (SettingValue::Text(value), SettingType::String) => setting
            .pattern
            .as_deref()
            .is_none_or(|pattern| pattern::matches(pattern, value)),
        (SettingValue::Text(_), SettingType::Path) => true,
        (SettingValue::List(_), SettingType::ListString) => true,
        (SettingValue::Map(_), SettingType::MapStringString) => true,
        _ => false,
    }
}

fn int_in_bounds(value: i64, setting: &SettingDecl) -> bool {
    setting.min.is_none_or(|min| value >= min) && setting.max.is_none_or(|max| value <= max)
}
