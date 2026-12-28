//! Canonical `SettingsSnapshot` records of ST-37 and their
//! resolution (ST-4, ST-47).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::validate::valid_setting_name;
use super::{SettingDecl, SettingValue, validate_setting_order};
use crate::bounds::{MAX_SETTING_NAME_BYTES, MAX_SETTINGS_SNAPSHOT_BYTES};
use crate::error::PackageError;
use crate::rpc::{decode_canonical, encode_canonical};

/// One resolved setting entry of ST-37; canonical field order is exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingEntry {
    name: String,
    value: SettingValue,
}

impl SettingEntry {
    /// The setting name (ST-8).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The resolved setting value.
    pub const fn value(&self) -> &SettingValue {
        &self.value
    }
}

/// One app's resolved settings snapshot of ST-37.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsSnapshot {
    entries: Vec<SettingEntry>,
}

impl SettingsSnapshot {
    /// Resolves the declared settings to their schema defaults.
    ///
    /// Entries keep the manifest's byte-wise name order.
    ///
    /// # Errors
    ///
    /// Those of [`Self::resolve`].
    pub fn from_defaults(settings: &[SettingDecl]) -> Result<Self, PackageError> {
        Self::resolve(settings, &BTreeMap::new())
    }

    /// Resolves each declared setting to its override by name, or to its
    /// schema default when the override is absent or invalid (ST-4, ST-17).
    ///
    /// Overrides of names that `settings` does not declare are ignored, so
    /// one override set serves every version of a package (ST-47).
    ///
    /// # Errors
    ///
    /// [`PackageError::UnsortedSettings`] or [`PackageError::DuplicateSetting`]
    /// when the declarations are not sorted and unique, or
    /// [`PackageError::SettingsSnapshotTooLarge`] when the canonical encoding
    /// exceeds `MAX_SETTINGS_SNAPSHOT_BYTES`.
    pub fn resolve(
        settings: &[SettingDecl],
        overrides: &BTreeMap<String, SettingValue>,
    ) -> Result<Self, PackageError> {
        validate_setting_order(settings)?;
        let entries = settings
            .iter()
            .map(|setting| SettingEntry {
                name: setting.name().to_owned(),
                value: overrides
                    .get(setting.name())
                    .filter(|value| setting.accepts(value))
                    .unwrap_or(setting.default_value())
                    .clone(),
            })
            .collect();
        let snapshot = Self { entries };
        snapshot.validate()?;
        if snapshot.encode().len() > MAX_SETTINGS_SNAPSHOT_BYTES {
            return Err(PackageError::SettingsSnapshotTooLarge);
        }
        Ok(snapshot)
    }

    /// Validate the snapshot entry names, ordering, and uniqueness (ST-37).
    fn validate(&self) -> Result<(), PackageError> {
        for entry in &self.entries {
            if entry.name.len() > MAX_SETTING_NAME_BYTES || !valid_setting_name(&entry.name) {
                return Err(PackageError::InvalidSettingSchema);
            }
        }
        if !self
            .entries
            .windows(2)
            .all(|pair| pair[0].name < pair[1].name)
        {
            if self
                .entries
                .windows(2)
                .any(|pair| pair[0].name == pair[1].name)
            {
                return Err(PackageError::DuplicateSetting);
            }
            return Err(PackageError::UnsortedSettings);
        }
        Ok(())
    }

    /// Decodes canonical postcard `SettingsSnapshot` bytes.
    ///
    /// # Errors
    ///
    /// [`PackageError::SettingsSnapshotTooLarge`] when the bytes exceed
    /// `MAX_SETTINGS_SNAPSHOT_BYTES`, [`PackageError::Malformed`] when the
    /// bytes are malformed or non-canonical, [`PackageError::InvalidSettingSchema`]
    /// for an invalid entry name, or the settings order errors for entries
    /// that are unsorted or duplicated.
    pub fn decode(bytes: &[u8]) -> Result<Self, PackageError> {
        if bytes.len() > MAX_SETTINGS_SNAPSHOT_BYTES {
            return Err(PackageError::SettingsSnapshotTooLarge);
        }
        let snapshot: Self = decode_canonical(bytes).map_err(|_| PackageError::Malformed)?;
        snapshot.validate()?;
        Ok(snapshot)
    }

    /// Canonical postcard encoding of the snapshot (ST-30, ST-37).
    pub fn encode(&self) -> Vec<u8> {
        encode_canonical(self)
    }

    /// The entries sorted byte-wise by name (ST-37).
    pub fn entries(&self) -> &[SettingEntry] {
        &self.entries
    }

    /// One resolved value by setting name.
    pub fn value(&self, name: &str) -> Option<&SettingValue> {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| &entry.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SettingScope, SettingType};
    use crate::{PackageError, SettingDecl};

    fn terminal_font_size() -> SettingDecl {
        SettingDecl::try_new(
            "font_size".to_owned(),
            SettingType::Int,
            SettingValue::Int(13),
            SettingScope::User,
            "Font size".to_owned(),
            "Terminal font size in points.".to_owned(),
            Some(8),
            Some(32),
            Vec::new(),
            None,
            false,
        )
        .expect("valid setting")
    }

    fn setting(name: &str, ty: SettingType, value: SettingValue) -> SettingDecl {
        SettingDecl::try_new(
            name.to_owned(),
            ty,
            value,
            SettingScope::Device,
            "Title".to_owned(),
            "Description".to_owned(),
            None,
            None,
            Vec::new(),
            None,
            false,
        )
        .expect("valid setting")
    }

    #[test]
    fn defaults_snapshot_encodes_canonically_for_terminal_font_size() {
        let snapshot =
            SettingsSnapshot::from_defaults(&[terminal_font_size()]).expect("snapshot resolves");
        assert_eq!(snapshot.entries().len(), 1, "case=entry-count");
        assert_eq!(snapshot.entries()[0].name(), "font_size", "case=name");
        assert_eq!(
            snapshot.entries()[0].value(),
            &SettingValue::Int(13),
            "case=default"
        );
        let bytes = snapshot.encode();
        // Independent oracle of ST-37/ST-29 canonical postcard: one-entry
        // list, name length 9 + text, SettingValue variant 1 (int), zigzag 13.
        let mut expected = vec![1, 9];
        expected.extend_from_slice(b"font_size");
        expected.extend_from_slice(&[1, 26]);
        assert_eq!(bytes, expected, "case=canonical-bytes");
        assert_eq!(
            SettingsSnapshot::decode(&bytes).expect("decodes"),
            snapshot,
            "case=roundtrip"
        );
    }

    #[test]
    fn st_17_an_override_wins_and_a_bad_one_falls_through_to_the_default() {
        let decls = [
            terminal_font_size(),
            setting("theme", SettingType::String, SettingValue::Text("a".into())),
        ];
        let int = SettingValue::Int;
        for (case, name, value, want) in [
            ("valid", "font_size", int(20), int(20)),
            ("lowest", "font_size", int(8), int(8)),
            ("highest", "font_size", int(32), int(32)),
            ("below", "font_size", int(7), int(13)),
            ("above", "font_size", int(33), int(13)),
            ("wrong-type", "font_size", SettingValue::Bool(true), int(13)),
            ("unset", "font_size", SettingValue::Unset, int(13)),
            ("undeclared", "scroll_speed", int(200), int(13)),
        ] {
            let overrides = BTreeMap::from([(name.to_owned(), value)]);
            let snapshot = SettingsSnapshot::resolve(&decls, &overrides).expect("resolves");
            assert_eq!(snapshot.value("font_size"), Some(&want), "case={case}");
            assert_eq!(snapshot.entries().len(), 2, "case={case}");
        }
    }

    #[test]
    fn snapshot_keeps_sorted_unique_declarations_and_value_variants() {
        let text = SettingValue::Text("plain".to_owned());
        let list = SettingValue::List(vec!["a".to_owned(), "b".to_owned()]);
        let map = SettingValue::Map(BTreeMap::from([("k".to_owned(), "v".to_owned())]));
        let decls = [
            setting("alpha", SettingType::String, text.clone()),
            setting("beta", SettingType::ListString, list.clone()),
            setting("gamma", SettingType::MapStringString, map.clone()),
        ];
        let snapshot = SettingsSnapshot::from_defaults(&decls).expect("sorted snapshot");
        let names: Vec<&str> = snapshot.entries().iter().map(SettingEntry::name).collect();
        assert_eq!(names, ["alpha", "beta", "gamma"], "case=sorted");
        assert_eq!(snapshot.value("beta"), Some(&list), "case=list");
        assert_eq!(snapshot.value("gamma"), Some(&map), "case=map");
        let bytes = snapshot.encode();
        let decoded = SettingsSnapshot::decode(&bytes).expect("canonical decode");
        assert_eq!(decoded, snapshot, "case=roundtrip");

        let mut unsorted = decls.clone();
        unsorted.reverse();
        assert_eq!(
            SettingsSnapshot::from_defaults(&unsorted),
            Err(PackageError::UnsortedSettings),
            "case=unsorted"
        );
        assert_eq!(
            SettingsSnapshot::from_defaults(&[decls[0].clone(), decls[0].clone()]),
            Err(PackageError::DuplicateSetting),
            "case=duplicate"
        );
    }

    #[test]
    fn snapshot_bounds_and_decoding_fail_closed() {
        let huge = SettingValue::Text("x".repeat(MAX_SETTINGS_SNAPSHOT_BYTES));
        let decl = setting("blob", SettingType::String, huge);
        assert_eq!(
            SettingsSnapshot::from_defaults(&[decl]),
            Err(PackageError::SettingsSnapshotTooLarge),
            "case=encode-bound"
        );
        assert_eq!(
            SettingsSnapshot::decode(&vec![0; MAX_SETTINGS_SNAPSHOT_BYTES + 1]),
            Err(PackageError::SettingsSnapshotTooLarge),
            "case=decode-bound"
        );
        assert_eq!(
            SettingsSnapshot::decode(&[1]),
            Err(PackageError::Malformed),
            "case=malformed"
        );
    }

    #[test]
    fn snapshot_decode_rejects_invalid_names_order_and_duplicates() {
        assert_eq!(
            SettingsSnapshot::decode(&[0])
                .expect("empty snapshot")
                .entries()
                .len(),
            0,
            "case=empty"
        );
        let invalid_name = SettingsSnapshot {
            entries: vec![SettingEntry {
                name: "Bad-Name".to_owned(),
                value: SettingValue::Unset,
            }],
        };
        assert_eq!(
            SettingsSnapshot::decode(&invalid_name.encode()),
            Err(PackageError::InvalidSettingSchema),
            "case=invalid-name"
        );
        let unsorted = SettingsSnapshot {
            entries: vec![
                SettingEntry {
                    name: "beta".to_owned(),
                    value: SettingValue::Text("b".to_owned()),
                },
                SettingEntry {
                    name: "alpha".to_owned(),
                    value: SettingValue::Text("a".to_owned()),
                },
            ],
        };
        assert_eq!(
            SettingsSnapshot::decode(&unsorted.encode()),
            Err(PackageError::UnsortedSettings),
            "case=decode-unsorted"
        );
        let duplicate = SettingsSnapshot {
            entries: vec![
                SettingEntry {
                    name: "alpha".to_owned(),
                    value: SettingValue::Text("a".to_owned()),
                },
                SettingEntry {
                    name: "alpha".to_owned(),
                    value: SettingValue::Text("b".to_owned()),
                },
            ],
        };
        assert_eq!(
            SettingsSnapshot::decode(&duplicate.encode()),
            Err(PackageError::DuplicateSetting),
            "case=decode-duplicate"
        );
    }
}
