//! App settings page of Deck Settings (`10-settings.md` › App settings rows,
//! components.md › Settings row).

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};

use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::keyboard_settings::{NOT_SAVED, message, readable};
use crate::render::style::{body, body_weight, element_id, focus_ring, hrow, typed};
use crate::tokens::{color, focus, layout, radius, row, space, typo};
use crate::view::app_settings::{AppSettingRow, Step, step_scope};

/// Selector of the failed-write line.
pub(crate) const NOT_SAVED_SELECTOR: &str = "chrome:app-setting-not-saved";

/// Title weight (components.md › Settings row); tokens.json has no weight
/// tokens besides the type styles.
const TITLE_WEIGHT: u16 = 600;

/// Selector of the scrolling page.
const PAGE_SELECTOR: &str = "chrome:app-setting-page";

/// The settings of the app titled `app`; it scrolls when the window is short.
pub(crate) fn app_settings_pane(app: &'static str, ui: &mut Ui) -> Stateful<Div> {
    let settings = &ui.app_settings.page;
    let mut card = div()
        .flex()
        .flex_col()
        .flex_none()
        .bg(color::BG_1)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6));
    for (index, setting) in settings.rows().iter().enumerate() {
        card = card.child(setting_row(app, setting, index > 0, ui));
    }
    let line = settings
        .not_saved()
        .then(|| message(NOT_SAVED_SELECTOR, failed_glyph(), NOT_SAVED.to_owned()));
    div()
        .id(element_id(PAGE_SELECTOR))
        .debug_selector(|| PAGE_SELECTOR.to_owned())
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(space::SP_3))
                .children(line)
                .child(card),
        )
}

fn setting_row(app: &'static str, setting: &AppSettingRow, separated: bool, ui: &mut Ui) -> Div {
    let modified = setting.is_modified();
    let title = hrow(0.0)
        .child(body(format!("{app} › "), color::FG_DIM))
        .child(body_weight(
            setting.title().to_owned(),
            color::FG,
            TITLE_WEIGHT,
        ));
    let text = div()
        .flex()
        .flex_col()
        .flex_1()
        .items_start()
        .min_w(px(0.0))
        .gap(px(space::SP_1))
        .child(title)
        .child(key_id(setting.key(), ui))
        .child(body(setting.description().to_owned(), color::FG_MUTED))
        .when(modified, |text| {
            let note = format!("modified · default {}", setting.default_value());
            text.child(typed(note, typo::MONO_META, color::FG_MUTED))
        });
    hrow(space::SP_6)
        .relative()
        .flex_none()
        .p(px(space::SP_3))
        .pl(px(space::SP_4))
        .when(separated, |row| {
            row.border_t(px(layout::HAIRLINE))
                .border_color(color::LINE_SUBTLE)
        })
        .when(modified, |row| row.child(modified_bar()))
        .child(text)
        .child(stepper(setting, ui))
}

/// The bar stops short of the rounded corners of the card.
fn modified_bar() -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(radius::R_6))
        .bottom(px(radius::R_6))
        .w(px(focus::ROW_WIDTH))
        .bg(color::FG_MUTED)
}

/// The key id, selected whole while it is focused (ST-56).
fn key_id(key: &str, ui: &mut Ui) -> Stateful<Div> {
    let scope = format!("chrome:app-setting-key:{key}");
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let selected = focus.is_focused(ui.window);
    let hue = if selected { color::FG } else { color::FG_MUTED };
    let owned = key.to_owned();
    readable(
        scope,
        key.to_owned(),
        typed(key.to_owned(), typo::MONO_META, hue),
    )
    .track_focus(&focus)
    .rounded(px(radius::R_3))
    .cursor_text()
    .when(selected, |id| id.bg(color::ACCENT_BORDER))
    .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
        view.copy_setting_key(&owned, &event.keystroke, cx);
    }))
}

fn stepper(setting: &AppSettingRow, ui: &mut Ui) -> Div {
    let (key, title) = (setting.key(), setting.title());
    let reset = setting.is_modified().then(|| {
        let scope = format!("chrome:app-setting-reset:{key}");
        let key = key.to_owned();
        icon_button(scope, "↺", ButtonVariant::Ghost, true, ui)
            .aria_label(format!("Reset {title}"))
            .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
                view.reset_setting(&key, cx);
            }))
    });
    let value = readable(
        format!("chrome:app-setting-value:{key}"),
        format!("{title}: {}", setting.value()),
        typed(setting.value().to_string(), typo::MONO_UI, color::FG),
    )
    .flex()
    .justify_center()
    .min_w(px(space::SP_12));
    hrow(space::SP_2)
        .flex_none()
        .w(px(layout::SETTINGS_CONTROL))
        .justify_end()
        .children(reset)
        .child(step_button(setting, Step::Decrease, ui))
        .child(value)
        .child(step_button(setting, Step::Increase, ui))
}

fn step_button(setting: &AppSettingRow, way: Step, ui: &mut Ui) -> Stateful<Div> {
    let (sign, verb) = match way {
        Step::Decrease => ("−", "Decrease"),
        Step::Increase => ("+", "Increase"),
    };
    let enabled = setting.stepped(way).is_some();
    let scope = step_scope(setting.key(), way);
    let key = setting.key().to_owned();
    icon_button(scope, sign, ButtonVariant::Secondary, enabled, ui)
        .aria_label(format!("{verb} {}", setting.title()))
        .when(enabled, |button| {
            button.on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
                view.step_setting(&key, way, cx);
            }))
        })
}

/// A square button that shows one sign.
fn icon_button(
    scope: String,
    sign: &'static str,
    variant: ButtonVariant,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    styled_button(scope, sign, variant, row::ROW_MD, enabled, ui)
        .w(px(row::ROW_MD))
        .px(px(0.0))
        // The border of a secondary button covers the ring, so it takes the
        // focus hue too.
        .when(enabled, |button| {
            button.focus(|style| focus_ring(style).border_color(color::ACCENT))
        })
}
