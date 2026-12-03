//! Settings row (components.md › Settings row; specs/10-settings.md, rules 23–25).

use std::rc::Rc;

use nsh_core::prelude::*;

use crate::components::{ButtonKind, Status, button, state_glyph};
use crate::style::{FOCUS_BAR, HAIRLINE, body, hrow, meta, mono, typed};
use crate::tokens::{color, radius, row, space, state, typo};

/// Control column (components.md › Settings row: 320px). Not a token.
const CONTROL_W: f32 = 320.0;

/// One setting's text: title, key id, description, scope tag, and its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingRow {
    /// Dim breadcrumb before the title (`Connectivity`).
    pub(crate) section: String,
    /// `Home relay`.
    pub(crate) title: String,
    /// `lattice.connectivity.relay`.
    pub(crate) key: String,
    /// What the setting does.
    pub(crate) description: String,
    /// `User` or `This deck`, on rows that allow a device override.
    pub(crate) scope: Option<String>,
    /// Modified (rule 24): the default's text, for `modified · default <value>` and `↺`.
    pub(crate) modified: Option<String>,
    /// Invalid input (rule 25): the code and the message under the control.
    pub(crate) error: Option<(String, String)>,
}

/// Settings row: text on the left, `control` on the right. A modified row adds the
/// `fg/muted` bar, `modified · default <value>`, and `↺` (`on_reset`).
///
/// The row follows `setting`; `control` is made once, so a field keeps its draft and focus
/// while the text, the tags or the error change.
pub(crate) fn settings_row(
    setting: Memo<SettingRow>,
    control: View,
    on_reset: impl Fn() + 'static,
) -> View {
    let modified = move || setting.with(|s| s.modified.is_some());
    let on_reset = Rc::new(on_reset);
    let text = view()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(space::SP_1))
        .child(dynamic(move || setting.with(title)))
        .child(dynamic(move || setting.with(|s| meta(s.key.clone()))))
        .child(dynamic(move || {
            setting.with(|s| body(s.description.clone(), color::FG_MUTED))
        }));
    let reset = move || {
        let on_reset = Rc::clone(&on_reset);
        button(ButtonKind::Secondary, "↺", None, row::ROW_SM)
            .flex_none()
            .label(setting.with(|s| format!("Reset {}", s.title)))
            .on_press(move |_: &PressEvent| on_reset())
    };
    let right = view()
        .flex_none()
        .w(px(CONTROL_W))
        .gap(px(space::SP_1))
        .child(
            hrow(space::SP_1)
                .justify_end()
                .child(control)
                .child(when(modified, reset)),
        )
        .child(dynamic(move || {
            setting.with(|s| {
                s.error
                    .as_ref()
                    .map(|(code, message)| field_error(code, message))
            })
        }));
    view()
        .flex_row()
        .items_start()
        .gap(px(space::SP_6))
        .py(px(space::SP_3))
        .pr(px(space::SP_3))
        .pl(px(space::SP_4))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE_SUBTLE)
        .border_l(move || px(if modified() { FOCUS_BAR } else { 0.0 }))
        .border_l_color(color::FG_MUTED)
        .child(text)
        .child(right)
}

/// Breadcrumb, title, scope tag and `modified · default <value>`.
fn title(setting: &SettingRow) -> View {
    hrow(space::SP_2)
        .flex_wrap()
        .child(body(format!("{} › ", setting.section), color::FG_MUTED))
        .child(body(setting.title.clone(), color::FG).font_weight(FontWeight(600)))
        .when_some(setting.scope.as_ref(), |t, s| t.child(scope_tag(s)))
        .when_some(setting.modified.as_ref(), |t, d| {
            t.child(meta(format!("modified · default {d}")).text_color(color::FG_MUTED))
        })
}

/// `User` / `This deck` chip.
fn scope_tag(scope: &str) -> View {
    view()
        .flex_none()
        .px(px(space::SP_1))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .child(meta(scope.to_owned()).text_color(color::FG_MUTED))
}

/// Error under a control: `error` square + code + message (rule 25).
fn field_error(code: &str, message: &str) -> View {
    hrow(space::SP_2)
        .items_start()
        .role(AccessibilityRole::Alert)
        .label(format!("{code} {message}"))
        .child(view().pt(px(space::SP_1)).child(state_glyph(Status::Error)))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(meta(code.to_owned()).text_color(state::ERROR))
                .child(body(message.to_owned(), color::FG)),
        )
}

/// Text field: `row/md`, `bg/1`, `line/strong` (`error` while `invalid`), mono. Enter
/// submits the draft.
pub(crate) fn text_field(
    name: &str,
    draft: Signal<String>,
    invalid: impl Fn() -> bool + 'static,
    submit: impl Fn(String) + 'static,
) -> View {
    let hovered = signal(false);
    let focused = signal(false);
    let border = move || field_border(invalid(), hovered.get(), focused.get());
    let field = typed(nsh_core::element::input(), typo::MONO_UI)
        .flex_1()
        .min_w(px(0.0))
        .text_color(color::FG)
        .caret_color(color::ACCENT)
        .label(name.to_owned())
        .auto_correct(false)
        .auto_capitalize(AutoCapitalize::None)
        .submit_behavior(SubmitBehavior::Submit)
        .value(move || draft.get())
        .on_change(move |t: &str| draft.set(t.to_owned()))
        .on_focus(move || focused.set(true))
        .on_blur(move || focused.set(false))
        .on_submit(move |t: &str| submit(t.to_owned()));
    hrow(space::SP_2)
        .flex_1()
        .min_w(px(0.0))
        .h(px(row::ROW_MD))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(border)
        .bg(color::BG_1)
        // Hover and focus are signals, so the error border wins over both.
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .child(field)
}

/// Border of a text field. Error wins over everything: while invalid, the border stays
/// `state/error` even when focused or hovered. Then focus (`accent`), then hover (`fg/dim`),
/// else `line/strong`.
pub(crate) fn field_border(invalid: bool, hovered: bool, focused: bool) -> Rgba {
    match (invalid, focused, hovered) {
        (true, _, _) => state::ERROR,
        (false, true, _) => color::ACCENT,
        (false, false, true) => color::FG_DIM,
        (false, false, false) => color::LINE_STRONG,
    }
}

/// Read-only value: dashed `line/strong` box on `bg/0`, lock, mono `fg/term`.
///
/// TBD: the `lock` icon (tokens.md › Icons) has no drawing in this crate yet; the label
/// says `read-only` to assistive tech, the dashed border shows it.
pub(crate) fn read_only_value(name: &str, value: &str) -> View {
    hrow(space::SP_2)
        .flex_1()
        .min_w(px(0.0))
        .h(px(row::ROW_MD))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_dashed()
        .border_color(color::LINE_STRONG)
        .bg(color::BG_0)
        .label(format!("{name}, read-only: {value}"))
        .child(mono(value.to_owned(), color::FG_TERM).truncate())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_border_wins_over_hover_and_focus() {
        assert_eq!(field_border(true, true, false), state::ERROR);
        assert_eq!(field_border(true, false, false), state::ERROR);
        // Invalid and focused: the error red stays, the accent does not replace it.
        assert_eq!(field_border(true, false, true), state::ERROR);
        assert_eq!(field_border(true, true, true), state::ERROR);
    }

    #[test]
    fn focus_is_accent_and_hover_is_fg_dim_when_valid() {
        assert_eq!(field_border(false, false, true), color::ACCENT);
        assert_eq!(field_border(false, true, true), color::ACCENT);
        assert_eq!(field_border(false, true, false), color::FG_DIM);
        assert_eq!(field_border(false, false, false), color::LINE_STRONG);
    }
}
