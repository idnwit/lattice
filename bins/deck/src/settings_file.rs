//! `<data_dir>/app-settings.toml`: the setting overrides of the apps
//! (`10-settings.md` › Storage, ST-58 to ST-68).

use std::collections::BTreeMap;
use std::path::Path;

use lattice_app_package::{SettingDecl, SettingValue};

use crate::data_file::DataFile;

/// The settings filename. Older versions left a `settings.toml` and a
/// `deck/settings.toml` of another format, which the deck leaves alone.
const SETTINGS_FILE: &str = "app-settings.toml";

/// Overrides of one app by setting name.
pub(crate) type Overrides = BTreeMap<String, SettingValue>;

/// The file, with everything in it that is not an override in use.
pub(crate) struct SettingsFile {
    file: DataFile,
    /// Unknown keys and invalid values, which every write keeps (ST-64).
    kept: toml::Table,
}

/// Key id of the setting `name` of `app_id`.
pub(crate) fn key_id(app_id: &str, name: &str) -> String {
    format!("{app_id}.{name}")
}

impl SettingsFile {
    /// Reads the overrides of `app_id` once, at start (ST-62); a value that
    /// is not valid for its setting falls back to the default (ST-63).
    pub(crate) fn open(dir: &Path, app_id: &str, declared: &[SettingDecl]) -> (Self, Overrides) {
        let (mut file, mut kept) = DataFile::open(dir, SETTINGS_FILE);
        let mut overrides = Overrides::new();
        for setting in declared {
            let key = key_id(app_id, setting.name());
            let Some(stored) = kept.get(&key) else {
                continue;
            };
            match value_of(stored).filter(|value| setting.accepts(value)) {
                Some(value) => {
                    kept.remove(&key);
                    if value != *setting.default_value() {
                        overrides.insert(setting.name().to_owned(), value);
                    }
                }
                None => {
                    file.mark_damaged();
                    tracing::warn!(key, "stored setting is invalid, using the default");
                }
            }
        }
        (Self { file, kept }, overrides)
    }

    /// Writes `overrides` of `app_id` after the user changed the setting
    /// `name`, and drops what the file kept for it (ST-45); `false` when the
    /// file was not replaced.
    pub(crate) fn save(&mut self, app_id: &str, name: &str, overrides: &Overrides) -> bool {
        self.kept.remove(&key_id(app_id, name));
        let mut table = self.kept.clone();
        for (name, value) in overrides {
            if let Some(value) = toml_of(value) {
                table.insert(key_id(app_id, name), value);
            }
        }
        self.file.write(&table)
    }
}

/// The setting value of a stored one; none for a kind the page cannot edit.
fn value_of(stored: &toml::Value) -> Option<SettingValue> {
    stored.as_integer().map(SettingValue::Int)
}

fn toml_of(value: &SettingValue) -> Option<toml::Value> {
    match value {
        SettingValue::Int(value) => Some(toml::Value::Integer(*value)),
        _ => None,
    }
}

#[cfg(test)]
#[path = "settings_file_tests.rs"]
mod tests;
