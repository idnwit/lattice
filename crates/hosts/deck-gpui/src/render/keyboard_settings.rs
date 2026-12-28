//! Keyboard section of Deck Settings (`11-shortcuts.md`, components.md ›
//! Shortcut row).

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::describe::glyph::{Glyph, failed_glyph, waiting_glyph};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::dialog::{KBD_BOTTOM_BORDER, KBD_PAD_X};
use crate::render::style::{body, element_id, focus_ring, glyph, hrow, label, meta, typed};
use crate::shortcuts::{Action, Chord, Group, OptionKey, Platform, Refusal};
use crate::tokens::{color, layout, radius, row, space, state, typo};
use crate::view::DeckView;
use crate::view::recorder::{
    CANCEL_SCOPE, Phase, RECORDER_SCOPE, Recorder, USE_SCOPE, change_scope, reset_scope,
};

/// Selector of the `Change` button of the Option key row.
pub(crate) const OPTION_CHANGE_SCOPE: &str = "chrome:shortcut-option";
/// Selector of the `Reset` button of the Option key row.
pub(crate) const OPTION_RESET_SCOPE: &str = "chrome:shortcut-option-reset";
/// Selector of `Reset all`.
pub(crate) const RESET_ALL_SCOPE: &str = "chrome:shortcut-reset-all";
/// Selector of the warning or refusal line.
pub(crate) const MESSAGE_SELECTOR: &str = "chrome:shortcut-message";
/// Selector of the failed-write line.
pub(crate) const NOT_SAVED_SELECTOR: &str = "chrome:shortcut-not-saved";

/// Line above the rows of a settings page after a failed write (SC-24).
pub(crate) const NOT_SAVED: &str = "Not saved. The change lasts until the deck closes.";

/// Selector of the scrolling page.
const PAGE_SELECTOR: &str = "chrome:shortcut-page";

/// The `Deck · Keyboard` pane; it scrolls when the window is short.
pub(crate) fn keyboard_settings_pane(ui: &mut Ui) -> Stateful<Div> {
    let mut pane = div().flex().flex_col().flex_none().gap(px(space::SP_3));
    if ui.keys.not_saved {
        pane = pane.child(message(
            NOT_SAVED_SELECTOR,
            failed_glyph(),
            NOT_SAVED.to_owned(),
        ));
    }
    pane = pane
        .child(group_card("Deck", Group::Deck, ui))
        .child(group_card("Terminal", Group::Terminal, ui));
    if ui.keys.shortcuts.any_changed() {
        let reset = button(
            RESET_ALL_SCOPE,
            "Reset all",
            "Reset all shortcuts",
            ButtonVariant::Secondary,
            ui,
            DeckView::reset_all_shortcuts,
        );
        pane = pane.child(hrow(space::SP_2).flex_none().child(reset));
    }
    div()
        .id(element_id(PAGE_SELECTOR))
        .debug_selector(|| PAGE_SELECTOR.to_owned())
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .child(pane)
}

fn group_card(title: &'static str, group: Group, ui: &mut Ui) -> Div {
    let mut card = div()
        .flex()
        .flex_col()
        .flex_none()
        .px(px(space::SP_4))
        .py(px(space::SP_3))
        .bg(color::BG_1)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .child(label(title));
    let actions = Action::ALL.into_iter().filter(|a| a.group() == group);
    for (index, action) in actions.enumerate() {
        card = card.child(action_row(action, index > 0, ui));
    }
    if group == Group::Terminal && ui.macos {
        card = card.child(option_row(ui));
    }
    card
}

/// One row: name, chip with its hint, and buttons in three equal columns.
fn row_frame(name: &'static str, chord: Div, buttons: Div, separated: bool) -> Div {
    let cell = || hrow(space::SP_2).flex_1().min_w(px(0.0));
    let mut frame = hrow(space::SP_3)
        .flex_none()
        .min_h(px(row::ROW_KEY))
        .child(cell().child(body(name, color::FG)))
        .child(cell().child(chord))
        .child(cell().justify_end().child(buttons));
    if separated {
        frame = frame
            .border_t(px(layout::HAIRLINE))
            .border_color(color::LINE_SUBTLE);
    }
    frame
}

fn action_row(action: Action, separated: bool, ui: &mut Ui) -> Div {
    match ui.keys.recorder {
        Some(recorder) if recorder.action == action => editing_row(recorder, separated, ui),
        _ => idle_row(action, separated, ui),
    }
}

fn idle_row(action: Action, separated: bool, ui: &mut Ui) -> Div {
    let platform = Platform::from_mac(ui.macos);
    let text = ui.keys.shortcuts.chord(action, platform).label(platform);
    let changed = ui.keys.shortcuts.is_changed(action);
    let name = action.name();
    let mut chord = hrow(space::SP_2).child(readable(
        format!("chrome:shortcut-chord:{}", action.id()),
        format!("{name}: {text}"),
        chip(&text, false),
    ));
    let mut buttons = hrow(space::SP_2);
    if changed {
        chord = chord.child(meta("changed"));
        buttons = buttons.child(button(
            reset_scope(action),
            "Reset",
            format!("Reset {name} shortcut"),
            ButtonVariant::Ghost,
            ui,
            move |view, cx| view.reset_shortcut(action, cx),
        ));
    }
    buttons = buttons.child(button(
        change_scope(action),
        "Change",
        format!("Change {name} shortcut"),
        ButtonVariant::Secondary,
        ui,
        move |view, cx| view.start_recording(action, cx),
    ));
    row_frame(name, chord, buttons, separated)
}

fn editing_row(recorder: Recorder, separated: bool, ui: &mut Ui) -> Div {
    let platform = Platform::from_mac(ui.macos);
    let name = recorder.action.name();
    let chord_text = |chord: Chord| chord.label(platform);
    let text = match recorder.phase {
        Phase::Recording => "Press keys".to_owned(),
        Phase::Warning(chord) | Phase::Refused(chord, _) => chord_text(chord),
    };
    let focus = ui.inputs.tab_stop_handle(RECORDER_SCOPE, ui.cx);
    let aria = format!("{name}: {text}");
    let slot = readable(RECORDER_SCOPE.to_owned(), aria, chip(&text, true))
        .track_focus(&focus)
        .focus(focus_ring)
        .rounded(px(radius::R_3));
    let row = row_frame(name, hrow(space::SP_2).child(slot), div(), separated);
    let mut block = div().flex().flex_col().flex_none().child(row);
    match recorder.phase {
        Phase::Recording => {}
        Phase::Warning(chord) => block = block.child(warning_line(&chord_text(chord), ui)),
        Phase::Refused(chord, refusal) => {
            block = block.child(refused_line(&chord_text(chord), refusal, ui));
        }
    }
    block
}

fn warning_line(chord: &str, ui: &mut Ui) -> Div {
    let mut text = format!("Programs in the terminal stop receiving {chord}.");
    if chord == "Ctrl+B" || chord == "⌃B" {
        text.push_str(" tmux uses it as its main key.");
    }
    let cancel = cancel_button(ui);
    let accept = button(
        USE_SCOPE,
        "Use anyway",
        "Use anyway",
        ButtonVariant::Secondary,
        ui,
        DeckView::use_warned_chord,
    );
    message(MESSAGE_SELECTOR, waiting_glyph(), text)
        .child(cancel)
        .child(accept)
}

fn refused_line(chord: &str, refusal: Refusal, ui: &mut Ui) -> Div {
    let text = match refusal {
        Refusal::Typing => {
            let command = if ui.macos { "Command" } else { "Alt" };
            format!("{chord} belongs to programs in the terminal. Add Ctrl or {command}.")
        }
        Refusal::Control => {
            format!("{chord} belongs to programs in the terminal. Add Shift or Alt.")
        }
        Refusal::Held(name) => format!("{chord} is used by {name}."),
        Refusal::NeedsDigit => "Press the modifiers with a digit from 1 to 9.".to_owned(),
    };
    let cancel = cancel_button(ui);
    message(MESSAGE_SELECTOR, failed_glyph(), text).child(cancel)
}

fn cancel_button(ui: &mut Ui) -> Stateful<Div> {
    button(
        CANCEL_SCOPE,
        "Cancel",
        "Cancel",
        ButtonVariant::Ghost,
        ui,
        DeckView::cancel_recording,
    )
}

/// A state line: glyph shape and text in the glyph's hue, then its buttons.
pub(crate) fn message(selector: &'static str, mark: Glyph, text: String) -> Div {
    let hue = mark.hue;
    debug_assert!(hue == state::ERROR || hue == state::WAITING);
    let line = div()
        .id(element_id(selector))
        .debug_selector(move || selector.to_owned())
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex_1()
        .min_w(px(0.0))
        .child(body(text, hue));
    hrow(space::SP_2)
        .flex_none()
        .min_h(px(row::ROW_KEY))
        .child(glyph(mark))
        .child(line)
}

/// The Key / chord chip of components.md.
fn chip(text: &str, active: bool) -> Div {
    let hue = if active { color::ACCENT } else { color::FG };
    div()
        .flex_none()
        .px(px(KBD_PAD_X))
        .py(px(layout::HAIRLINE))
        .bg(color::BG_2)
        .border(px(layout::HAIRLINE))
        .border_b(px(KBD_BOTTOM_BORDER))
        .border_color(if active {
            color::ACCENT
        } else {
            color::LINE_STRONG
        })
        .rounded(px(radius::R_3))
        .child(typed(text.to_owned(), typo::MONO_META, hue))
}

/// Visible content that also reaches the accessibility tree as `aria`.
pub(crate) fn readable(selector: String, aria: String, content: Div) -> Stateful<Div> {
    div()
        .id(element_id(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Label)
        .aria_label(aria)
        .flex_none()
        .child(content)
}

fn button(
    scope: impl Into<gpui::SharedString>,
    text: &'static str,
    aria: impl Into<gpui::SharedString>,
    variant: ButtonVariant,
    ui: &mut Ui,
    run: impl Fn(&mut DeckView, &mut gpui::Context<DeckView>) + 'static,
) -> Stateful<Div> {
    styled_button(scope, text, variant, row::ROW_SM, true, ui)
        .aria_label(aria.into())
        .on_click(
            ui.cx
                .listener(move |view, _: &ClickEvent, _, cx| run(view, cx)),
        )
}

/// The macOS-only Option key row (SC-18).
fn option_row(ui: &mut Ui) -> Div {
    let option = ui.keys.shortcuts.option_key();
    let (value, hint, other) = match option {
        OptionKey::Alt => ("Works as Alt", "⌥B jumps back a word", OptionKey::Text),
        OptionKey::Text => ("Types characters", "⌥B types ∫", OptionKey::Alt),
    };
    let chord = hrow(space::SP_2)
        .child(readable(
            "chrome:shortcut-option-value".to_owned(),
            format!("Option key: {value}"),
            chip(value, false),
        ))
        .child(meta(hint));
    let mut buttons = hrow(space::SP_2);
    if option != OptionKey::default() {
        buttons = buttons.child(button(
            OPTION_RESET_SCOPE,
            "Reset",
            "Reset Option key setting",
            ButtonVariant::Ghost,
            ui,
            |view, cx| view.set_option_key(OptionKey::default(), cx),
        ));
    }
    buttons = buttons.child(button(
        OPTION_CHANGE_SCOPE,
        "Change",
        "Change Option key setting",
        ButtonVariant::Secondary,
        ui,
        move |view, cx| view.set_option_key(other, cx),
    ));
    row_frame("Option key on macOS", chord, buttons, true)
}
