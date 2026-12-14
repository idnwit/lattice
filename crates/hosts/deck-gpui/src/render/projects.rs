//! Worker-panel project and session tree of `docs/specs/ui/07-projects.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, div, px,
};

use lattice_deck_model::{ChromeInput, ShellFrame, ShellInput, ShellSurface};

use crate::describe::projects::{
    EMPTY_DETAIL, EMPTY_TITLE, ProjectRowDesc, ProjectSessionDesc, ProjectsBody, describe_projects,
};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::chrome::{extension_fragment, panel_column};
use crate::render::pane::empty_state;
use crate::render::style::{HAIRLINE, element_id, hrow, label, meta, typed};
use crate::tokens::{color, row, space, typo};

/// Focus scope and debug selector of the header `+ Project` action.
pub(crate) const PROJECT_OPEN_SCOPE: &str = "chrome:projects-open";
/// Focus scope and debug selector of the PS-7 empty-state `+ Project` action.
pub(crate) const PROJECT_EMPTY_OPEN_SCOPE: &str = "chrome:projects-empty-open";
/// Debug selector of the PS-7 empty state.
pub(crate) const PROJECT_EMPTY_SELECTOR: &str = "chrome:projects-empty";

/// Worker panel: the project tree and the eligible app fragments beside it.
pub(crate) fn worker_panel(frame: &ShellFrame, width: f32, ui: &mut Ui) -> Div {
    let active = frame.workers().iter().any(|entry| entry.active());
    let mut section = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .child(header(active, ui));
    if active {
        match describe_projects(frame.projects(), frame.projects_confirmed()) {
            ProjectsBody::Hidden => {}
            ProjectsBody::Empty => section = section.child(empty_section(ui)),
            ProjectsBody::Rows(rows) => {
                for project in &rows {
                    section = section.child(project_row(project));
                    for session in &project.sessions {
                        section = section.child(session_row(session));
                    }
                }
            }
        }
    }
    panel_column(width)
        .border_r(px(HAIRLINE))
        .child(section)
        .children(
            frame
                .worker_panel()
                .iter()
                .map(|fragment| extension_fragment(fragment, ShellSurface::WorkerPanel, ui)),
        )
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
fn project_row(project: &ProjectRowDesc) -> Stateful<Div> {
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
        .child(typed(project.name.clone(), typo::MONO_UI, hue))
        .child(div().flex_1())
        .children(
            project
                .folder
                .as_ref()
                .map(|folder| meta(folder.clone()).min_w(px(0.0)).truncate()),
        )
}

/// One session row nested beneath its project (PS-5); selection is a later
/// slice, so the row is non-interactive here.
fn session_row(session: &ProjectSessionDesc) -> Stateful<Div> {
    let selector = format!("session:{}", session.id);
    hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .flex_none()
        .h(px(row::ROW_SM))
        .pl(px(space::SP_4))
        .pr(px(space::SP_1))
        .child(typed(session.title.clone(), typo::MONO_UI, color::FG_TERM))
}
