//! Settings of the built-in terminal app on the deck: their overrides, the
//! page rows, and the push to every open viewer (`10-settings.md`).

use std::error::Error;
use std::path::Path;

use lattice_app_package::{Package, SettingDecl, SettingValue};
use lattice_deck_gpui::{AppSettingRow, AppSettings, ScrollSpeed, SettingEdit};
use lattice_reliable_contract::ReliableConn;
use lattice_terminal_package::{APP_ID, PACKAGE_BYTES, SCROLL_SPEED_SETTING};

use super::DeckHost;
use crate::settings_file::{Overrides, SettingsFile, key_id};

/// Stepper step of the scroll speed, in percent.
const SCROLL_SPEED_STEP: i64 = 25;
/// Stepper step of every other setting.
const STEP: i64 = 1;

/// The terminal settings and where their overrides are stored.
pub(super) struct TerminalSettings {
    declared: Vec<SettingDecl>,
    /// Valid values that differ from their default.
    overrides: Overrides,
    /// Absent without a data dir; changes then last for this run.
    file: Option<SettingsFile>,
    not_saved: bool,
}

impl TerminalSettings {
    /// The settings the embedded terminal package declares, at defaults.
    ///
    /// # Errors
    ///
    /// The embedded package is invalid.
    pub(super) fn embedded() -> Result<Self, Box<dyn Error>> {
        let package = Package::decode(PACKAGE_BYTES)?;
        Ok(Self {
            declared: package.manifest().settings().to_vec(),
            overrides: Overrides::new(),
            file: None,
            not_saved: false,
        })
    }

    fn open(&mut self, data_dir: &Path) {
        let (file, overrides) = SettingsFile::open(data_dir, APP_ID, &self.declared);
        self.file = Some(file);
        self.overrides = overrides;
    }

    /// Applies one edit and stores it; the change stays when that fails
    /// (ST-61). An unknown key or an invalid value changes nothing.
    fn edit(&mut self, key: &str, edit: SettingEdit) {
        let mut declared = self.declared.iter();
        let Some(setting) = declared.find(|setting| key_id(APP_ID, setting.name()) == key) else {
            return;
        };
        let name = setting.name();
        match edit {
            SettingEdit::Set(value) => {
                let value = SettingValue::Int(value);
                if !setting.accepts(&value) {
                    return;
                }
                if value == *setting.default_value() {
                    self.overrides.remove(name);
                } else {
                    self.overrides.insert(name.to_owned(), value);
                }
            }
            SettingEdit::Reset => {
                self.overrides.remove(name);
            }
        }
        if let Some(file) = self.file.as_mut() {
            self.not_saved = !file.save(APP_ID, name, &self.overrides);
        }
    }

    fn page(&self) -> AppSettings {
        let rows = self.declared.iter().filter_map(|setting| self.row(setting));
        AppSettings::new(rows.collect(), self.scroll_speed(), self.not_saved)
    }

    /// The row of a bounded `int` setting (ST-49).
    fn row(&self, setting: &SettingDecl) -> Option<AppSettingRow> {
        let SettingValue::Int(default) = setting.default_value() else {
            return None;
        };
        let step = if setting.name() == SCROLL_SPEED_SETTING {
            SCROLL_SPEED_STEP
        } else {
            STEP
        };
        let row = AppSettingRow::try_new(
            key_id(APP_ID, setting.name()),
            setting.title(),
            setting.description(),
            (setting.min()?, setting.max()?),
            *default,
            step,
        )?;
        Some(match self.overrides.get(setting.name()) {
            Some(SettingValue::Int(value)) => row.with_value(*value),
            _ => row,
        })
    }

    /// The scroll speed of every terminal (TSET-6, TSET-8).
    fn scroll_speed(&self) -> ScrollSpeed {
        let Some(SettingValue::Int(percent)) = self.overrides.get(SCROLL_SPEED_SETTING) else {
            return ScrollSpeed::NORMAL;
        };
        u32::try_from(*percent)
            .ok()
            .and_then(ScrollSpeed::try_new)
            .unwrap_or_default()
    }
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Reads the overrides of `data_dir` and stores later changes there.
    #[must_use]
    pub(crate) fn with_settings_file(mut self, data_dir: &Path) -> Self {
        self.settings.open(data_dir);
        self.push_settings();
        self
    }

    /// The settings as the view shows them.
    pub(super) fn settings_page(&self) -> AppSettings {
        self.settings.page()
    }

    /// Applies one edit of the settings page to every open terminal (ST-57).
    pub(super) fn edit_setting(&mut self, key: &str, edit: SettingEdit) -> AppSettings {
        self.settings.edit(key, edit);
        self.push_settings();
        self.settings.page()
    }

    fn push_settings(&mut self) {
        let Self {
            workers,
            viewers,
            settings,
            ..
        } = self;
        viewers.set_overrides(APP_ID, settings.overrides.clone());
        for binding in workers.values_mut() {
            if let Some(session) = binding.session.as_mut() {
                session.settings_changed(viewers);
            }
        }
        self.kick();
    }
}
