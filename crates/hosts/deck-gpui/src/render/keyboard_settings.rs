//! Keyboard section of Deck Settings (`10-settings.md`, `IN-3`).

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};

use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::style::{body, element_id, focus_ring, hrow, label, meta};
use crate::tokens::{color, layout, opacity, radius, row, space};
use crate::view::chord_config::{ChordFallbackConfig, FallbackModifiers};
use crate::view::chord_label::chord_label;
use crate::view::terminal_input::ChromeChord;

/// Debug selector of the Keyboard settings Reset action.
pub(crate) const SETTINGS_KEYBOARD_RESET_SCOPE: &str = "chrome:settings-keyboard-reset";
/// Debug selector of the Keyboard settings binding summary line.
pub(crate) const SETTINGS_KEYBOARD_SUMMARY_SELECTOR: &str = "chrome:settings-keyboard-summary";
/// Debug selector of the unmodified tier's chord list.
const UNMODIFIED_HINT_SELECTOR: &str = "chrome:settings-keyboard-hint-unmodified";
/// Debug selector of the shifted tier's chord list.
const SHIFTED_HINT_SELECTOR: &str = "chrome:settings-keyboard-hint-shifted";

/// Non-Super fallback chord configuration pane for `Deck · Keyboard`.
pub(crate) fn keyboard_settings_pane(ui: &mut Ui) -> Div {
    let config = *ui.chord_fallback;
    let unmod = config.unmodified();
    let shifted = config.shifted();
    let macos = ui.macos;
    let mut pane = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_4))
        .p(px(space::SP_4))
        .bg(color::BG_1)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .child(keyboard_header())
        .child(fallback_tier_row(
            TierRowSpec {
                title: "Unmodified chords",
                chords_hint: unmodified_hint(macos, &config),
                hint_selector: UNMODIFIED_HINT_SELECTOR,
                tier_slug: "unmodified",
                current: unmod,
                other_tier: shifted,
                collision_reason: "Used by shifted chords",
                is_shifted: false,
            },
            ui,
        ))
        .child(
            div()
                .flex_none()
                .h(px(layout::HAIRLINE))
                .bg(color::LINE_SUBTLE),
        )
        .child(fallback_tier_row(
            TierRowSpec {
                title: "Shifted chords",
                chords_hint: chord_label(ChromeChord::ForceKillTab, macos, &config),
                hint_selector: SHIFTED_HINT_SELECTOR,
                tier_slug: "shifted",
                current: shifted,
                other_tier: unmod,
                collision_reason: "Used by unmodified chords",
                is_shifted: true,
            },
            ui,
        ))
        .child(keyboard_summary_row(macos, config));
    if let Some(reset_row) = keyboard_reset_row(config, ui) {
        pane = pane.child(reset_row);
    }
    pane
}

fn keyboard_header() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(space::SP_1))
        .child(label("Fallback modifiers (Linux & Windows)"))
        .child(meta(
            "Used when Super is unavailable (IN-3). Super/Command stays active everywhere.",
        ))
}

/// Unmodified chords that do something, in the running platform's form
/// (IN-24, IN-25). Unbuilt actions are left out.
fn unmodified_hint(macos: bool, config: &ChordFallbackConfig) -> String {
    let label = |chord| chord_label(chord, macos, config);
    format!(
        "{}–9 · {} · {} · {}",
        label(ChromeChord::SelectWorkerSlot(0)),
        label(ChromeChord::ToggleSidebar),
        label(ChromeChord::Settings),
        label(ChromeChord::NewTab),
    )
}

fn keyboard_summary_row(macos: bool, config: ChordFallbackConfig) -> Stateful<Div> {
    let summary = format!(
        "Force kill tab: {} · New tab: {}",
        chord_label(ChromeChord::ForceKillTab, macos, &config),
        chord_label(ChromeChord::NewTab, macos, &config),
    );
    readable_meta(SETTINGS_KEYBOARD_SUMMARY_SELECTOR, summary)
}

/// Meta text that also reaches the accessibility tree.
fn readable_meta(selector: &'static str, text: String) -> Stateful<Div> {
    div()
        .id(element_id(selector))
        .debug_selector(move || selector.to_string())
        .role(Role::Label)
        .aria_label(text.clone())
        .child(meta(text))
}

fn keyboard_reset_row(config: ChordFallbackConfig, ui: &mut Ui) -> Option<Div> {
    let defaults = ChordFallbackConfig::default();
    if config == defaults {
        return None;
    }
    let reset = styled_button(
        SETTINGS_KEYBOARD_RESET_SCOPE,
        "Reset",
        ButtonVariant::Secondary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
        view.reset_chord_fallback(cx);
    }));
    Some(
        hrow(space::SP_3)
            .flex_none()
            .child(meta(format!(
                "modified · default {} / {}",
                defaults.unmodified().label(),
                defaults.shifted().label()
            )))
            .child(reset),
    )
}

struct TierRowSpec {
    title: &'static str,
    chords_hint: String,
    hint_selector: &'static str,
    tier_slug: &'static str,
    current: FallbackModifiers,
    other_tier: FallbackModifiers,
    collision_reason: &'static str,
    is_shifted: bool,
}

fn fallback_tier_row(spec: TierRowSpec, ui: &mut Ui) -> Div {
    let mut presets = hrow(space::SP_2).flex_wrap();
    for preset in FallbackModifiers::PRESETS {
        presets = presets.child(fallback_preset_button(
            spec.tier_slug,
            preset,
            preset == spec.current,
            preset == spec.other_tier,
            spec.collision_reason,
            spec.is_shifted,
            ui,
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(space::SP_2))
        .child(
            hrow(space::SP_2)
                .justify_between()
                .child(body(spec.title, color::FG))
                .child(readable_meta(spec.hint_selector, spec.chords_hint)),
        )
        .child(presets)
}

fn fallback_preset_button(
    tier_slug: &'static str,
    preset: FallbackModifiers,
    selected: bool,
    collides: bool,
    collision_reason: &'static str,
    is_shifted: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope = format!("chrome:settings-keyboard-{tier_slug}:{}", preset.slug());
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let label_text = preset.label();
    let aria = if collides {
        format!("{label_text} · {collision_reason}")
    } else {
        label_text.to_owned()
    };
    let selector = scope.clone();
    let base = hrow(space::SP_1)
        .id(element_id(scope))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(aria)
        .aria_selected(selected)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(layout::HAIRLINE))
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .bg(if selected { color::BG_3 } else { color::BG_2 })
        .child(body(
            label_text,
            if selected { color::FG } else { color::FG_MUTED },
        ));
    if collides {
        return base
            .opacity(opacity::DISABLED_OPACITY)
            .child(meta(format!("· {collision_reason}")));
    }
    base.track_focus(&focus)
        .focus(focus_ring)
        .cursor_pointer()
        .when(!selected, |btn| {
            btn.hover(|style| style.bg(color::BG_3))
                .active(|style| style.bg(color::BG_4))
        })
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            if is_shifted {
                view.set_chord_fallback_shifted(preset, cx);
            } else {
                view.set_chord_fallback_unmodified(preset, cx);
            }
        }))
}
