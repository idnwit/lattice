//! Worker-panel project and session tree of `docs/specs/ui/07-projects.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, MouseButton, MouseDownEvent, ParentElement, Role,
    Stateful, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ShellFrame, ShellInput, ShellSurface, WorkerId, WorkerRailEntry,
};

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::link_glyph;
use crate::describe::projects::{
    ADD_SESSION_LABEL, EMPTY_DETAIL, EMPTY_TITLE, ProjectRowDesc, ProjectSessionDesc, ProjectsBody,
    SESSION_CREATING_COPY, describe_projects, session_create_status,
};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::chrome::{extension_fragment, panel_column};
use crate::render::context_menu::ContextMenuTarget;
use crate::render::pane::empty_state;
use crate::render::settings::SettingsScope;
use crate::render::style::{
    body, element_id, focus_ring, focus_row, glyph, hrow, label, link_latency_label, meta, typed,
};
use crate::tokens::{TypeStyle, color, focus, layout::HAIRLINE, opacity, radius, row, space, typo};

/// Debug selector of the compact worker card at the top of the worker panel.
pub(crate) const WORKER_CARD_SELECTOR: &str = "chrome:worker-card";
/// Height of the `cpu` and `mem` progress meter tracks in points (`components.md › Progress meter`).
const METER_HEIGHT: f32 = 3.0;

/// Focus scope and debug selector of the header `+ Project` action.
pub(crate) const PROJECT_OPEN_SCOPE: &str = "chrome:projects-open";
/// Focus scope and debug selector of the PS-7 empty-state `+ Project` action.
pub(crate) const PROJECT_EMPTY_OPEN_SCOPE: &str = "chrome:projects-empty-open";
/// Debug selector of the PS-7 empty state.
pub(crate) const PROJECT_EMPTY_SELECTOR: &str = "chrome:projects-empty";
/// Focus scope and debug selector of the pinned Worker settings footer row.
pub(crate) const WORKER_SETTINGS_OPEN_SCOPE: &str = "chrome:worker-settings-open";

/// Worker panel: compact worker card, project tree, and eligible app fragments.
pub(crate) fn worker_panel(frame: &ShellFrame, width: f32, ui: &mut Ui) -> Div {
    let active_entry = frame.workers().iter().find(|entry| entry.active());
    let active_worker = active_entry.map(|entry| entry.id().clone());
    let mut section = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .child(header(active_worker.is_some(), ui));
    if let Some(worker) = active_worker {
        let selected = frame
            .workspace()
            .selected_session()
            .map(|session| session.id());
        let body = describe_projects(
            frame.projects(),
            frame.projects_confirmed(),
            selected,
            frame.workspace(),
            |project_id| frame.session_create(project_id),
        );
        match body {
            ProjectsBody::Hidden => {}
            ProjectsBody::Empty => section = section.child(empty_section(ui)),
            ProjectsBody::Rows(rows) => section = section.child(project_rows(&rows, &worker, ui)),
        }
    }
    panel_column(width)
        .border_r(px(HAIRLINE))
        .children(active_entry.map(worker_card))
        .child(section)
        .children(
            frame
                .worker_panel()
                .iter()
                .map(|fragment| extension_fragment(fragment, ShellSurface::WorkerPanel, false, ui)),
        )
        .child(div().flex_1())
        .child(worker_settings_footer(ui))
}

fn worker_settings_footer(ui: &mut Ui) -> Div {
    let selected = ui.settings_mode == Some(SettingsScope::Worker);
    let focus = ui.inputs.tab_stop_handle(WORKER_SETTINGS_OPEN_SCOPE, ui.cx);
    let row_el = hrow(space::SP_2)
        .id(element_id(WORKER_SETTINGS_OPEN_SCOPE))
        .debug_selector(|| WORKER_SETTINGS_OPEN_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("Worker settings")
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_row)
        .relative()
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .when(selected, |row| {
            row.bg(color::BG_3)
                .child(session_selected_mark("worker-settings"))
        })
        .cursor_pointer()
        .when(!selected, |row| {
            row.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        })
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.open_worker_settings(cx);
        }))
        .child(body(
            "⚙",
            if selected { color::FG } else { color::FG_MUTED },
        ))
        .child(body(
            "Worker settings",
            if selected { color::FG } else { color::FG_TERM },
        ));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .pt(px(space::SP_2))
        .border_t(px(HAIRLINE))
        .border_color(color::LINE)
        .child(row_el)
}

/// Compact Worker card (`components.md › Worker card`) above `PROJECTS`.
fn worker_card(entry: &WorkerRailEntry) -> Stateful<Div> {
    let header_row = hrow(space::SP_2)
        .flex_none()
        .child(glyph(link_glyph(entry.link().mark())))
        .child(
            typed(
                entry.title().to_owned(),
                TypeStyle {
                    weight: 600,
                    ..typo::MONO_UI
                },
                color::FG,
            )
            .min_w(px(0.0))
            .truncate(),
        )
        .child(div().flex_1())
        .child(meta(link_latency_label(entry.link())));
    div()
        .id(element_id(WORKER_CARD_SELECTOR))
        .debug_selector(|| WORKER_CARD_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_none()
        .p(px(space::SP_3))
        .gap(px(space::SP_2))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE)
        .rounded(px(radius::R_3))
        .child(header_row)
        .child(telemetry_meter("cpu", entry.telemetry().cpu_bp()))
        .child(telemetry_meter("mem", entry.telemetry().mem_bp()))
}

fn telemetry_meter(name: &'static str, value_bp: Option<u16>) -> Div {
    let clamped = value_bp.map(|bp| bp.min(10_000));
    let track = div()
        .flex_1()
        .h(px(METER_HEIGHT))
        .bg(color::LINE)
        .when_some(clamped, |track, bp| {
            let fraction = f32::from(bp) / 10_000.0;
            let fill_selector = format!("chrome:worker-card-{name}-fill");
            track.child(
                div()
                    .debug_selector(move || fill_selector.clone())
                    .h_full()
                    .w(gpui::relative(fraction))
                    .bg(color::FG_MUTED),
            )
        });
    let label = clamped.map_or_else(|| "—".to_owned(), format_telemetry_percent);
    hrow(space::SP_2)
        .flex_none()
        .child(meta(name))
        .child(track)
        .child(meta(label))
}

fn format_telemetry_percent(bp: u16) -> String {
    let pct = (u32::from(bp) + 50) / 100;
    format!("{pct}%")
}

/// Confirmed project rows with their sessions, inline create status, and
/// `+ Session` entries (PS-1..PS-5, PS-13, PS-37..PS-49).
fn project_rows(rows: &[ProjectRowDesc], worker: &WorkerId, ui: &mut Ui) -> Div {
    let mut section = div().flex().flex_col().flex_none().gap(px(space::SP_1));
    for project in rows {
        section = section.child(project_row(project, ui));
        if let Some(status) = session_create_status(&project.session_create) {
            section = section.child(session_create_status_row(&project.id, &status));
        }
        for session in &project.sessions {
            section = section.child(session_row(session, worker, ui));
        }
        if !project.synthetic {
            section = section.child(add_session_row(project, worker, ui));
        }
    }
    section
}

/// PROJECTS header with the `+ Project` action when a worker is active.
///
/// TBD: 00-frame.md names the worker panel only; `PROJECTS` follows the
/// 07-projects.md wireframe.
fn header(active: bool, ui: &mut Ui) -> Div {
    let header = hrow(space::SP_2).flex_none().child(label("PROJECTS"));
    if !active {
        return header;
    }
    let open = ShellInput::Chrome(ChromeInput::OpenProjectCreate);
    let button = styled_button(
        PROJECT_OPEN_SCOPE,
        "+ Project",
        ButtonVariant::Ghost,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        // Opening the dialog is device-local chrome (FR-9).
        let _delivery = view.emit(open.clone(), cx);
    }));
    header.child(div().flex_1()).child(button)
}

/// PS-7 empty state with its one `+ Project` recovery action.
fn empty_section(ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenProjectCreate);
    let button = styled_button(
        PROJECT_EMPTY_OPEN_SCOPE,
        "+ Project",
        ButtonVariant::Primary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(open.clone(), cx);
    }));
    div()
        .id(element_id(PROJECT_EMPTY_SELECTOR))
        .debug_selector(|| PROJECT_EMPTY_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .gap(px(space::SP_2))
        .child(empty_state(EMPTY_TITLE, EMPTY_DETAIL))
        .child(button)
}

/// One project row: display name and, when known, its folder (PS-4).
///
/// Synthetic rows of absent project records expose no context-menu actions (PSA-2).
fn project_row(project: &ProjectRowDesc, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("project:{}", project.id);
    let hue = if project.synthetic {
        color::FG_MUTED
    } else {
        color::FG
    };
    hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_1))
        .when(!project.synthetic, |row| {
            let menu_id = project.id.clone();
            let menu_title = project.name.clone();
            row.on_mouse_down(
                MouseButton::Right,
                ui.cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                    view.open_context_menu(
                        ContextMenuTarget::Project {
                            id: menu_id.clone(),
                            title: menu_title.clone(),
                        },
                        event.position,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
        })
        .child(typed(project.name.clone(), typo::MONO_UI, hue))
        .child(div().flex_1())
        .children(
            project
                .folder
                .as_ref()
                .map(|folder| meta(folder.clone()).min_w(px(0.0)).truncate()),
        )
}

/// One session row nested beneath its project (PS-5, PS-16, PS-58).
///
/// Selected: `bg/3` fill plus the `focus/row`-wide left bar in `accent`.
/// Focus: the shared 1px inset `accent` ring; activation is click, Enter, or
/// Space because the row is a focusable button with a click listener.
fn session_row(session: &ProjectSessionDesc, worker: &WorkerId, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("session:{}", session.id);
    let scope = format!("chrome:session:{}", session.id);
    let selected = session.selected && ui.settings_mode.is_none();
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let select = ShellInput::Chrome(ChromeInput::SelectSession {
        worker: worker.clone(),
        session_id: session.id.clone(),
    });
    let menu_id = session.id.clone();
    let menu_title = session.title.clone();
    hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(session.title.clone())
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_row)
        .relative()
        .flex_none()
        .h(px(row::ROW_SM))
        .pl(px(space::SP_4))
        .pr(px(space::SP_1))
        .when(selected, |row| row.bg(color::BG_3))
        .cursor_pointer()
        .when(!selected, |row| {
            row.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        })
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Session selection is device-local chrome; it changes no shared state.
            view.close_settings(cx);
            let _delivery = view.emit(select.clone(), cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            ui.cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                view.open_context_menu(
                    ContextMenuTarget::Session {
                        id: menu_id.clone(),
                        title: menu_title.clone(),
                    },
                    event.position,
                    cx,
                );
                cx.stop_propagation();
            }),
        )
        .when(selected, |row| {
            row.child(session_selected_mark(&session.id))
        })
        .children(session.state_glyph.map(glyph))
        .child(session_title(session, selected))
        .child(div().flex_1())
        .children(session.tab_count.map(|count| meta(count.to_string())))
}

fn session_title(session: &ProjectSessionDesc, selected: bool) -> gpui::Div {
    typed(
        session.title.clone(),
        typo::MONO_UI,
        if selected { color::FG } else { color::FG_TERM },
    )
    .min_w(px(0.0))
    .truncate()
}

fn session_selected_mark(session_id: &str) -> Stateful<Div> {
    let mark = format!("session-selected:{session_id}");
    div()
        .id(element_id(mark.clone()))
        .debug_selector(move || mark)
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(focus::ROW_WIDTH))
        .bg(color::ACCENT)
}

/// `+ Session` entry beneath one known project row (PS-13, PS-37, PS-38).
///
/// While the project's create is in flight the entry dims and emits nothing;
/// the inline waiting row carries the progress text.
fn add_session_row(project: &ProjectRowDesc, worker: &WorkerId, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("project-add-session:{}", project.id);
    let pending = project.session_create.pending();
    let base = hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("Add session to {}", project.name))
        .flex_none()
        .h(px(row::ROW_SM))
        .pl(px(space::SP_4))
        .pr(px(space::SP_1));
    if pending {
        return base
            .opacity(opacity::DISABLED_OPACITY)
            .child(typed(ADD_SESSION_LABEL, typo::MONO_UI, color::FG_MUTED))
            .child(meta(format!("· {SESSION_CREATING_COPY}")));
    }
    let scope = format!("chrome:project-add-session:{}", project.id);
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let create = ShellInput::Chrome(ChromeInput::SubmitSessionCreate {
        worker: worker.clone(),
        project: project.id.clone(),
    });
    base.track_focus(&focus)
        .focus(focus_ring)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Creation gates in the model; the host sends the workspace action.
            let _delivery = view.emit(create.clone(), cx);
        }))
        .child(typed(ADD_SESSION_LABEL, typo::MONO_UI, color::FG_MUTED))
}

/// Inline waiting or error status row beneath a project (PS-49).
fn session_create_status_row(project_id: &str, status: &DialogStatus) -> Div {
    let selector = if status.failed {
        format!("session-create-error:{project_id}")
    } else {
        format!("session-create-pending:{project_id}")
    };
    let glyph_selector = if status.failed {
        format!("session-create-error-glyph:{project_id}")
    } else {
        format!("session-create-pending-glyph:{project_id}")
    };
    let text = if status.failed {
        typed(
            status.copy.clone(),
            typo::MONO_META,
            crate::tokens::state::ERROR,
        )
    } else {
        meta(status.copy.clone())
    };
    hrow(space::SP_2)
        .flex_none()
        .pl(px(space::SP_4))
        .pr(px(space::SP_1))
        .debug_selector(move || selector)
        .child(
            div()
                .id(element_id(glyph_selector.clone()))
                .debug_selector(move || glyph_selector)
                .flex_none()
                .child(glyph(status.glyph)),
        )
        .child(text)
}
