//! In-deck Settings views of `docs/specs/ui/10-settings.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, IntoElement as _, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::WorkerRailEntry;

use crate::describe::glyph::link_glyph;
use crate::render::Ui;
use crate::render::app_settings::app_settings_pane;
use crate::render::keyboard_settings::keyboard_settings_pane;
use crate::render::pane::empty_state;
use crate::render::style::{
    body, element_id, focus_ring, glyph, hrow, label, link_latency_label, meta, typed,
};
use crate::tokens::{color, focus, layout, radius, row, space, typo};

/// Debug selector of the Deck Settings view root.
pub(crate) const SETTINGS_VIEW_SELECTOR: &str = "chrome:settings-view";
/// Debug selector of the Worker Settings view root.
pub(crate) const WORKER_SETTINGS_VIEW_SELECTOR: &str = "chrome:worker-settings-view";
/// Debug selector of the ST-5 `no-content` empty state.
pub(crate) const SETTINGS_NO_CONTENT_SELECTOR: &str = "chrome:settings-no-content";
/// Debug selector of the read-only worker notice.
pub(crate) const SETTINGS_WORKER_NOTICE_SELECTOR: &str = "chrome:settings-worker-notice";

/// Which settings surface replaces the workspace (`10-settings.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsScope {
    /// Deck-local preferences (`Appearance`, `Keyboard`, `Apps ▾`).
    Deck,
    /// Read-only per-worker view opened from the worker panel footer.
    Worker,
}

/// Active navigation node inside Deck Settings (`10-settings.md` ST-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// `Appearance` deck preferences.
    #[default]
    Appearance,
    /// `Keyboard` deck preferences.
    Keyboard,
    /// `Apps ▾` -> `Terminal` section.
    AppsTerminal,
}

/// Tabless Deck Settings view: left `DECK` / `APPS ▾` tree + right content pane (ST-1..ST-3).
pub(crate) fn deck_view(ui: &mut Ui) -> Stateful<Div> {
    div()
        .id(element_id(SETTINGS_VIEW_SELECTOR))
        .debug_selector(|| SETTINGS_VIEW_SELECTOR.to_string())
        .flex()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(nav_tree(ui))
        .child(deck_content_pane(ui))
}

/// Tabless Worker Settings center pane (ST-4, ST-5).
pub(crate) fn worker_view(workers: &[WorkerRailEntry]) -> Stateful<Div> {
    let base = div()
        .id(element_id(WORKER_SETTINGS_VIEW_SELECTOR))
        .debug_selector(|| WORKER_SETTINGS_VIEW_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .p(px(space::SP_6))
        .gap(px(space::SP_4));
    let Some(entry) = workers.iter().find(|entry| entry.active()) else {
        return base.child(no_content_state(
            "Configurable settings for this worker are not yet available on the deck.",
        ));
    };
    base.child(worker_header(entry))
        .child(worker_read_only_notice(entry))
        .child(no_content_state(
            "Configurable settings for this worker are not yet available on the deck.",
        ))
}

fn nav_tree(ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(layout::PANEL_WORKER))
        .min_h(px(0.0))
        .p(px(space::SP_2))
        .gap(px(space::SP_1))
        .bg(color::BG_1)
        .border_r(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .child(div().px(px(space::SP_2)).child(label("Deck")))
        .child(tree_row(
            "chrome:settings-nav-appearance",
            "Appearance",
            SettingsSection::Appearance,
            false,
            ui,
        ))
        .child(tree_row(
            "chrome:settings-nav-keyboard",
            "Keyboard",
            SettingsSection::Keyboard,
            false,
            ui,
        ))
        .child(
            div()
                .pt(px(space::SP_2))
                .px(px(space::SP_2))
                .child(label("Apps ▾")),
        )
        .child(tree_row(
            "chrome:settings-nav-apps",
            "Terminal",
            SettingsSection::AppsTerminal,
            true,
            ui,
        ))
}

fn tree_row(
    scope: &'static str,
    title: &'static str,
    target: SettingsSection,
    indented: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selected = *ui.settings_section == target;
    let focus = ui.inputs.tab_stop_handle(scope, ui.cx);
    hrow(space::SP_2)
        .id(element_id(scope))
        .debug_selector(move || scope.to_owned())
        .role(Role::Button)
        .aria_label(title)
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_ring)
        .relative()
        .flex_none()
        .h(px(row::ROW_SM))
        .pl(px(if indented { space::SP_4 } else { space::SP_2 }))
        .pr(px(space::SP_2))
        .rounded(px(radius::R_3))
        .when(selected, |row| row.bg(color::BG_3))
        .cursor_pointer()
        .when(!selected, |row| {
            row.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        })
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.select_settings_section(target, cx);
        }))
        .when(selected, |row| {
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(focus::ROW_WIDTH))
                    .bg(color::ACCENT),
            )
        })
        .child(
            body(title, if selected { color::FG } else { color::FG_TERM })
                .min_w(px(0.0))
                .truncate(),
        )
}

fn deck_content_pane(ui: &mut Ui) -> Div {
    let heading = match ui.settings_section {
        SettingsSection::Appearance => "Deck · Appearance",
        SettingsSection::Keyboard => "Deck · Keyboard",
        SettingsSection::AppsTerminal => "Deck · Terminal",
    };
    let header = hrow(space::SP_3)
        .flex_none()
        .justify_between()
        .child(typed(heading, typo::HEADING, color::FG))
        .child(meta("Local to this deck"));
    let body_content = match ui.settings_section {
        SettingsSection::Appearance => {
            no_content_state("Appearance settings are not yet configurable on the deck.")
                .into_any_element()
        }
        SettingsSection::Keyboard => keyboard_settings_pane(ui).into_any_element(),
        SettingsSection::AppsTerminal if ui.app_settings.page.rows().is_empty() => {
            no_content_state("Terminal settings are not yet configurable on the deck.")
                .into_any_element()
        }
        SettingsSection::AppsTerminal => app_settings_pane("Terminal", ui).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .p(px(space::SP_6))
        .gap(px(space::SP_4))
        .child(header)
        .child(body_content)
}

fn worker_header(entry: &WorkerRailEntry) -> Div {
    hrow(space::SP_3)
        .flex_none()
        .justify_between()
        .child(typed(
            format!("Worker · {}", entry.title()),
            typo::HEADING,
            color::FG,
        ))
        .child(meta("Read-only on deck"))
}

fn worker_read_only_notice(entry: &WorkerRailEntry) -> Stateful<Div> {
    hrow(space::SP_2)
        .id(element_id(SETTINGS_WORKER_NOTICE_SELECTOR))
        .debug_selector(|| SETTINGS_WORKER_NOTICE_SELECTOR.to_string())
        .flex_none()
        .p(px(space::SP_3))
        .bg(color::BG_1)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .rounded(px(radius::R_6))
        .child(glyph(link_glyph(entry.link().mark())))
        .child(
            typed(entry.id().as_str().to_owned(), typo::MONO_UI, color::FG)
                .min_w(px(0.0))
                .truncate(),
        )
        .child(div().flex_1())
        .child(meta(link_latency_label(entry.link())))
}

fn no_content_state(detail: &'static str) -> Stateful<Div> {
    div()
        .id(element_id(SETTINGS_NO_CONTENT_SELECTOR))
        .debug_selector(|| SETTINGS_NO_CONTENT_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_none()
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .p(px(space::SP_8))
        .child(empty_state("No settings available", detail))
}
