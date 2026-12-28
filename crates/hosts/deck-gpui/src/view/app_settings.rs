//! App settings of the deck: the rows the host resolved, and the edits it
//! gets back (`10-settings.md` › App settings rows).
//!
//! The view knows no app: the host names each row and applies each edit.

use std::rc::Rc;

use gpui::{App, ClipboardItem, Context, Keystroke, Window};

use super::DeckView;
use super::terminal_scroll::ScrollSpeed;
use crate::shortcuts::{Action, Resolved};

/// One `int` setting, resolved by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettingRow {
    key: String,
    title: String,
    description: String,
    min: i64,
    max: i64,
    default: i64,
    value: i64,
    step: i64,
}

impl AppSettingRow {
    /// A row for the setting `key`, still at its default; none unless
    /// `min <= default <= max` and `step` is positive.
    pub fn try_new(
        key: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        (min, max): (i64, i64),
        default: i64,
        step: i64,
    ) -> Option<Self> {
        ((min..=max).contains(&default) && step > 0).then(|| Self {
            key: key.into(),
            title: title.into(),
            description: description.into(),
            min,
            max,
            default,
            value: default,
            step,
        })
    }

    /// The row with `value`, clamped to the bounds.
    #[must_use]
    pub fn with_value(mut self, value: i64) -> Self {
        self.value = value.clamp(self.min, self.max);
        self
    }

    /// Key id, `<app id>.<name>`.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Title of the setting.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// Description of the setting.
    pub(crate) fn description(&self) -> &str {
        &self.description
    }

    /// The value in use.
    pub(crate) const fn value(&self) -> i64 {
        self.value
    }

    /// The default of the setting.
    pub(crate) const fn default_value(&self) -> i64 {
        self.default
    }

    /// Whether the value is not the default (ST-52).
    pub(crate) const fn is_modified(&self) -> bool {
        self.value != self.default
    }

    /// The value one step away, clamped; none at that bound (ST-50, ST-51).
    pub(crate) fn stepped(&self, way: Step) -> Option<i64> {
        let next = match way {
            Step::Decrease => self.value.saturating_sub(self.step),
            Step::Increase => self.value.saturating_add(self.step),
        };
        let next = next.clamp(self.min, self.max);
        (next != self.value).then_some(next)
    }
}

/// Direction of a stepper button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Decrease,
    Increase,
}

impl Step {
    const fn other(self) -> Self {
        match self {
            Self::Decrease => Self::Increase,
            Self::Increase => Self::Decrease,
        }
    }
}

/// One user edit of a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingEdit {
    /// Use this value, which is within the bounds of the row.
    Set(i64),
    /// Go back to the default.
    Reset,
}

/// Everything the view needs of the app settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppSettings {
    rows: Vec<AppSettingRow>,
    scroll_speed: ScrollSpeed,
    not_saved: bool,
}

impl AppSettings {
    /// The rows in display order, and the scroll speed of every terminal.
    /// `not_saved` tells that the last change was not written (ST-61).
    pub fn new(rows: Vec<AppSettingRow>, scroll_speed: ScrollSpeed, not_saved: bool) -> Self {
        Self {
            rows,
            scroll_speed,
            not_saved,
        }
    }

    /// The rows in display order.
    pub(crate) fn rows(&self) -> &[AppSettingRow] {
        &self.rows
    }

    /// The scroll speed of every terminal.
    pub(crate) const fn scroll_speed(&self) -> ScrollSpeed {
        self.scroll_speed
    }

    /// Whether the last change was not written.
    pub(crate) const fn not_saved(&self) -> bool {
        self.not_saved
    }
}

/// Host callback that applies one edit of the setting with this key id and
/// answers with the settings to show.
///
/// It runs while the `DeckView` is being updated, so it never touches the
/// view.
pub type AppSettingsSink = Rc<dyn Fn(&str, SettingEdit, &mut App) -> AppSettings>;

/// The settings shown, and where their edits go.
#[derive(Default)]
pub(crate) struct AppSettingsState {
    pub(crate) page: AppSettings,
    sink: Option<AppSettingsSink>,
    /// Scope to focus once the next frame renders it.
    focus: Option<String>,
}

/// Selector of one stepper button.
pub(crate) fn step_scope(key: &str, way: Step) -> String {
    match way {
        Step::Decrease => format!("chrome:app-setting-decrease:{key}"),
        Step::Increase => format!("chrome:app-setting-increase:{key}"),
    }
}

impl DeckView {
    /// Shows `settings` and reports every edit to `sink`.
    #[must_use]
    pub fn with_app_settings(mut self, settings: AppSettings, sink: AppSettingsSink) -> Self {
        self.show_app_settings(settings);
        self.app_settings.sink = Some(sink);
        self
    }

    #[cfg(test)]
    pub(crate) fn set_app_settings(&mut self, settings: AppSettings, sink: AppSettingsSink) {
        self.show_app_settings(settings);
        self.app_settings.sink = Some(sink);
    }

    /// The speed also reaches every open terminal (VT-98).
    fn show_app_settings(&mut self, settings: AppSettings) {
        self.inputs
            .terminals
            .set_scroll_speed(settings.scroll_speed());
        self.app_settings.page = settings;
    }

    /// Changes `key` by one step.
    pub(crate) fn step_setting(&mut self, key: &str, way: Step, cx: &mut Context<Self>) {
        if let Some(value) = self
            .setting_row(key)
            .and_then(|setting| setting.stepped(way))
        {
            self.edit_setting(key, SettingEdit::Set(value), way, cx);
        }
    }

    /// Removes the override of `key` (ST-53).
    pub(crate) fn reset_setting(&mut self, key: &str, cx: &mut Context<Self>) {
        self.edit_setting(key, SettingEdit::Reset, Step::Increase, cx);
    }

    fn setting_row(&self, key: &str) -> Option<&AppSettingRow> {
        let rows = self.app_settings.page.rows();
        rows.iter().find(|setting| setting.key() == key)
    }

    /// Has the host apply `edit`, shows its answer, and focuses the stepper
    /// button `way`, or the other one when that is disabled now (ST-55).
    fn edit_setting(&mut self, key: &str, edit: SettingEdit, way: Step, cx: &mut Context<Self>) {
        let Some(sink) = self.app_settings.sink.clone() else {
            return;
        };
        let settings = sink(key, edit, cx);
        self.show_app_settings(settings);
        self.app_settings.focus = self.setting_row(key).and_then(|setting| {
            let enabled = |way: &Step| setting.stepped(*way).is_some();
            let way = [way, way.other()].into_iter().find(enabled)?;
            Some(step_scope(key, way))
        });
        cx.notify();
    }

    /// Focuses what the last edit asked for, now that it is rendered.
    pub(super) fn apply_app_settings_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(scope) = self.app_settings.focus.take() {
            self.focus_scope(&scope, window, cx);
        }
    }

    /// Copies the focused key id on the copy chord (ST-56).
    pub(crate) fn copy_setting_key(
        &mut self,
        key: &str,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) {
        if self.resolved_chord(keystroke, cx) == Some(Resolved::Action(Action::Copy)) {
            cx.write_to_clipboard(ClipboardItem::new_string(key.to_owned()));
            cx.stop_propagation();
        }
    }
}
