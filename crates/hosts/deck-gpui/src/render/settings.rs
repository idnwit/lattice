//! In-deck Settings view of `docs/specs/ui/10-settings.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ShellFrame, ShellInput, TabFrame, WorkerId, WorkerRailEntry,
};

use crate::describe::glyph::link_glyph;
use crate::render::pane::empty_state;
use crate::render::style::{
    body, element_id, focus_ring, glyph, hrow, label, link_latency_label, meta, typed,
};
use crate::render::{Ui, tab_state_glyph};
use crate::tokens::{color, focus, layout::HAIRLINE, radius, row, space, typo};

/// Debug selector of the Settings view root.
pub(crate) const SETTINGS_VIEW_SELECTOR: &str = "chrome:settings-view";
/// Debug selector of the ST-5 `no-content` empty state.
pub(crate) const SETTINGS_NO_CONTENT_SELECTOR: &str = "chrome:settings-no-content";
/// Debug selector of the read-only worker notice.
pub(crate) const SETTINGS_WORKER_NOTICE_SELECTOR: &str = "chrome:settings-worker-notice";

/// Active navigation node inside the Settings view (ST-3).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// `Appearance` deck preferences.
    #[default]
    Appearance,
    /// `Keyboard` deck preferences.
    Keyboard,
    /// Selected paired worker under `Workers ▾`.
    Worker(WorkerId),
    /// `Apps ▾` section.
    Apps,
}

/// Full Settings tab surface replacing the workspace while active (ST-1..ST-5).
pub(crate) fn view(frame: &ShellFrame, ui: &mut Ui) -> Stateful<Div> {
    let tabs = frame
        .workspace()
        .selected_session()
        .map(|session| session.tabs())
        .unwrap_or(&[]);
    let active_worker = frame
        .workers()
        .iter()
        .find(|entry| entry.active())
        .map(|entry| entry.id());
    let body = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(nav_tree(frame.workers(), ui))
        .child(content_pane(frame.workers(), ui));
    div()
        .id(element_id(SETTINGS_VIEW_SELECTOR))
        .debug_selector(|| SETTINGS_VIEW_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(tab_header(tabs, active_worker, ui))
        .child(body)
}

fn tab_header(tabs: &[TabFrame], worker: Option<&WorkerId>, ui: &mut Ui) -> Div {
    let close_focus = ui.inputs.tab_stop_handle("chrome:settings-close", ui.cx);
    let close_btn = div()
        .id(element_id("chrome:settings-close"))
        .debug_selector(|| "chrome:settings-close".to_string())
        .role(Role::Button)
        .aria_label("Close settings")
        .track_focus(&close_focus)
        .focus(focus_ring)
        .px(px(space::SP_1))
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.toggle_settings(cx);
        }))
        .child(meta("×"));
    let settings_tab = hrow(space::SP_2)
        .relative()
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .bg(color::BG_3)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(focus::TAB_WIDTH))
                .bg(color::ACCENT),
        )
        .child(typed("Settings", typo::MONO_UI, color::FG))
        .child(close_btn);
    div()
        .flex()
        .flex_row()
        .flex_none()
        .h(px(row::ROW_MD))
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .children(tabs.iter().map(|tab| session_tab(tab, worker, ui)))
        .child(settings_tab)
}

fn session_tab(tab: &TabFrame, worker: Option<&WorkerId>, ui: &mut Ui) -> Stateful<Div> {
    let id = format!("chrome:settings-session-tab:{}", tab.id());
    let select = worker.map(|worker| {
        ShellInput::Chrome(ChromeInput::SelectTab {
            worker: worker.clone(),
            tab_id: tab.id().to_owned(),
        })
    });
    hrow(space::SP_2)
        .id(element_id(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::Tab)
        .aria_label(tab.title().to_owned())
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.toggle_settings(cx);
            if let Some(input) = &select {
                let _delivery = view.emit(input.clone(), cx);
            }
        }))
        .child(glyph(tab_state_glyph(tab)))
        .child(typed(
            tab.title().to_owned(),
            typo::MONO_UI,
            color::FG_MUTED,
        ))
}

fn nav_tree(workers: &[WorkerRailEntry], ui: &mut Ui) -> Div {
    let mut tree = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(crate::tokens::layout::PANEL_WORKER))
        .min_h(px(0.0))
        .p(px(space::SP_2))
        .gap(px(space::SP_1))
        .bg(color::BG_1)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .child(tree_row(
            "chrome:settings-nav-appearance",
            "Appearance",
            SettingsSection::Appearance,
            None,
            false,
            ui,
        ))
        .child(tree_row(
            "chrome:settings-nav-keyboard",
            "Keyboard",
            SettingsSection::Keyboard,
            None,
            false,
            ui,
        ))
        .child(
            div()
                .pt(px(space::SP_2))
                .px(px(space::SP_2))
                .child(label("Workers ▾")),
        );
    for entry in workers {
        let scope = format!("chrome:settings-nav-worker:{}", entry.id().as_str());
        tree = tree.child(tree_row(
            scope,
            entry.title().to_owned(),
            SettingsSection::Worker(entry.id().clone()),
            Some(link_glyph(entry.link().mark())),
            true,
            ui,
        ));
    }
    tree.child(
        div()
            .pt(px(space::SP_2))
            .px(px(space::SP_2))
            .child(label("Apps ▾")),
    )
    .child(tree_row(
        "chrome:settings-nav-apps",
        "Terminal",
        SettingsSection::Apps,
        None,
        true,
        ui,
    ))
}

fn tree_row(
    scope: impl Into<String>,
    title: impl Into<String>,
    target: SettingsSection,
    mark: Option<crate::describe::glyph::Glyph>,
    indented: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope = scope.into();
    let title = title.into();
    let selected = ui.settings_section == &target;
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    hrow(space::SP_2)
        .id(element_id(scope.clone()))
        .debug_selector(move || scope.clone())
        .role(Role::Button)
        .aria_label(title.clone())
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
            view.select_settings_section(target.clone(), cx);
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
        .children(mark.map(glyph))
        .child(
            body(title, if selected { color::FG } else { color::FG_TERM })
                .min_w(px(0.0))
                .truncate(),
        )
}

fn content_pane(workers: &[WorkerRailEntry], ui: &mut Ui) -> Div {
    let base = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .p(px(space::SP_6))
        .gap(px(space::SP_4));
    match ui.settings_section {
        SettingsSection::Appearance => base
            .child(typed("Appearance", typo::HEADING, color::FG))
            .child(no_content_state()),
        SettingsSection::Keyboard => base
            .child(typed("Keyboard", typo::HEADING, color::FG))
            .child(no_content_state()),
        SettingsSection::Apps => base
            .child(typed("Terminal", typo::HEADING, color::FG))
            .child(no_content_state()),
        SettingsSection::Worker(worker_id) => {
            let Some(entry) = workers.iter().find(|entry| entry.id() == worker_id) else {
                return base.child(no_content_state());
            };
            base.child(worker_header(entry))
                .child(worker_read_only_notice(entry))
                .child(no_content_state())
        }
    }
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
        .border(px(HAIRLINE))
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

fn no_content_state() -> Stateful<Div> {
    div()
        .id(element_id(SETTINGS_NO_CONTENT_SELECTOR))
        .debug_selector(|| SETTINGS_NO_CONTENT_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_none()
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .p(px(space::SP_8))
        .child(empty_state(
            "No settings available",
            "Configurable settings for this section are not yet available on the deck",
        ))
}
