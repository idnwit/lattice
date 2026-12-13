//! Minimal desktop shell composition over `lattice-deck-model` frames.

use std::rc::Rc;

use lattice_deck_model::{
    ChromeInput, ExtensionFragment, PlacementContent, PlacementFrame, ShellFrame, ShellInput,
    ShellSurface, ViewerInput, WorkerRailEntry,
};
use nsh_core::prelude::*;

use crate::chrome::{
    PanelEdge, empty_state, panel, section_label, status_bar, title_bar, worker_row,
};
use crate::notice::notice_slot;
use crate::style::{HAIRLINE, body, hrow, meta, spacer};
use crate::tokens::{color, row, space};
use crate::tree::{Delivery, ViewerEvent, view_tree};

/// Host callback receiving shell input and reporting whether it was delivered.
pub type InputSink = Rc<dyn Fn(ShellInput) -> Delivery>;

// TBD: panel widths are not defined in docs/specs/ui or tokens.json. Which
// widths do the worker and tools panels use? Until the spec answers, these
// harness measurements stay local and are not tokens.
/// Worker panel width in points.
const WORKER_PANEL_WIDTH: f32 = 224.0;
/// Tools panel width in points.
const TOOLS_PANEL_WIDTH: f32 = 280.0;

/// Renders a reactive shell frame and reports shell input through `on_input`.
///
/// The interpreter is generic: every app node goes through the same vocabulary-v0
/// implementation regardless of application id or demo content.
pub fn deck_shell(frame: impl IntoReactive<ShellFrame>, on_input: InputSink) -> View {
    let frame = frame.into_reactive();
    let title = frame.clone();
    let rail_frame = frame.clone();
    let rail_input = on_input.clone();
    let status = frame.clone();
    view()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(color::BG_0)
        .child(dynamic(move || {
            let frame = title.get();
            title_bar(
                frame.title_bar().worker_title().to_owned(),
                frame.title_bar().link().cloned(),
            )
        }))
        .child(
            view()
                .flex_1()
                .flex_row()
                .min_h(px(0.0))
                .child(
                    view()
                        .flex_none()
                        .w(px(row::ROW_TOUCH + space::SP_2))
                        .py(px(space::SP_2))
                        .gap(px(space::SP_1))
                        .items_center()
                        .bg(color::BG_1)
                        .border_r(px(HAIRLINE))
                        .border_color(color::LINE)
                        .label("Workers")
                        .child(each(
                            move || rail_frame.get().workers().to_vec(),
                            |entry: &WorkerRailEntry| entry.id().as_str().to_owned(),
                            move |entry, _| {
                                let row_input = rail_input.clone();
                                dynamic(move || {
                                    worker_row(entry.get(), row_input.clone()).into_element()
                                })
                            },
                        )),
                )
                .child(worker_panel(frame.clone(), on_input.clone()))
                .child(workspace_region(frame.clone(), on_input.clone()))
                .child(tools_panel(frame.clone(), on_input.clone())),
        )
        .child(status_region(status, on_input))
}

fn worker_panel(frame: Reactive<ShellFrame>, on_input: InputSink) -> View {
    let list = frame.clone();
    let empty = frame;
    panel("Worker panel", WORKER_PANEL_WIDTH, PanelEdge::Left).child(
        view()
            .p(px(space::SP_3))
            .gap(px(space::SP_3))
            .child(section_label("WORKER"))
            .child(each(
                move || list.get().worker_panel().to_vec(),
                |fragment: &ExtensionFragment| fragment.instance().as_str().to_owned(),
                move |fragment, _| {
                    extension_fragment(fragment, ShellSurface::WorkerPanel, on_input.clone())
                },
            ))
            .child(dynamic(move || {
                if empty.get().worker_panel().is_empty() {
                    meta("No worker fragments").into_element()
                } else {
                    view().into_element()
                }
            })),
    )
}

fn tools_panel(frame: Reactive<ShellFrame>, on_input: InputSink) -> AnyElement {
    let visible = frame.clone();
    let list = frame;
    dynamic(move || {
        if visible.get().tools_panel().is_empty() {
            return view().flex_none().w(px(0.0)).into_element();
        }
        let fragments = list.clone();
        let fragment_input = on_input.clone();
        panel("Tools panel", TOOLS_PANEL_WIDTH, PanelEdge::Right)
            .child(
                view()
                    .p(px(space::SP_3))
                    .gap(px(space::SP_3))
                    .child(section_label("TOOLS"))
                    .child(each(
                        move || fragments.get().tools_panel().to_vec(),
                        |fragment: &ExtensionFragment| fragment.instance().as_str().to_owned(),
                        move |fragment, _| {
                            extension_fragment(
                                fragment,
                                ShellSurface::Tools,
                                fragment_input.clone(),
                            )
                        },
                    )),
            )
            .into_element()
    })
}

fn extension_fragment(
    fragment: ReadSignal<ExtensionFragment>,
    surface: ShellSurface,
    on_input: InputSink,
) -> View {
    let instance = fragment.get_untracked().instance().clone();
    let nodes_fragment = fragment;
    let nodes = move || nodes_fragment.get().nodes().to_vec();
    let dismiss_input = on_input.clone();
    let dismiss_instance = instance.clone();
    let on_viewer = Rc::new(move |event: ViewerEvent| {
        on_input(ShellInput::Viewer(ViewerInput::new(
            instance.clone(),
            surface,
            event.key,
            event.event,
        )))
    });
    view()
        .flex_none()
        .rounded(px(crate::tokens::radius::R_3))
        .label(move || format!("{} fragment", fragment.get().app()))
        .child(dynamic(move || {
            let input = dismiss_input.clone();
            let instance = dismiss_instance.clone();
            notice_slot(
                fragment.get().notice().cloned(),
                Rc::new(move || {
                    // Dismissal is device-local chrome; it has no delivery to surface.
                    let _delivery = input(ShellInput::Chrome(ChromeInput::DismissNotice {
                        instance: instance.clone(),
                    }));
                }),
            )
        }))
        .child(view_tree(nodes, on_viewer))
}

fn workspace_region(frame: Reactive<ShellFrame>, on_input: InputSink) -> View {
    let sessions = frame.clone();
    let empty = frame;
    view()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .label("Workspace")
        .child(each(
            move || sessions.get().workspace().sessions().to_vec(),
            |session| session.id().to_owned(),
            move |session, _| session_view(session, on_input.clone()),
        ))
        .child(dynamic(move || {
            if empty.get().workspace().sessions().is_empty() {
                empty_state(
                    "No workspace",
                    "Placements appear here when the worker publishes them",
                )
                .into_element()
            } else {
                view().into_element()
            }
        }))
}

fn session_view(
    session: ReadSignal<lattice_deck_model::SessionFrame>,
    on_input: InputSink,
) -> View {
    let session_label = session;
    view()
        .flex_1()
        .min_h(px(0.0))
        .label(move || format!("Session {}", session_label.get().title()))
        .child(each(
            move || session.get().tabs().to_vec(),
            |tab| tab.id().to_owned(),
            move |tab, _| tab_view(tab, on_input.clone()),
        ))
}

fn tab_view(tab: ReadSignal<lattice_deck_model::TabFrame>, on_input: InputSink) -> View {
    let tabs = tab;
    let placement_input = on_input;
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            hrow(space::SP_2)
                .flex_none()
                .h(px(row::ROW_SM))
                .px(px(space::SP_3))
                .bg(color::BG_1)
                .border_b(px(HAIRLINE))
                .border_color(color::LINE)
                .child(dynamic(move || {
                    body(tab.get().title().to_owned(), color::FG).into_element()
                }))
                .child(dynamic(move || {
                    meta(tab.get().id().to_owned()).into_element()
                })),
        )
        .child(view().flex_1().flex_row().min_h(px(0.0)).child(each(
            move || tabs.get().placements().to_vec(),
            |placement: &PlacementFrame| placement.id().to_owned(),
            move |placement, _| placement_view(placement, placement_input.clone()),
        )))
}

fn placement_view(placement: ReadSignal<PlacementFrame>, on_input: InputSink) -> View {
    let nodes_placement = placement;
    let nodes = move || match nodes_placement.get().content() {
        PlacementContent::Ready { nodes, .. } | PlacementContent::FailedInstance { nodes, .. } => {
            nodes.clone()
        }
        _ => Vec::new(),
    };
    let event_placement = placement;
    let viewer_input = on_input.clone();
    let on_viewer = Rc::new(move |event: ViewerEvent| {
        // The instance behind a placement may change after this row is built,
        // so the target is read from the current placement at event time
        // rather than captured stale at construction.
        viewer_input(ShellInput::Viewer(ViewerInput::new(
            event_placement.get().instance().clone(),
            ShellSurface::Main,
            event.key,
            event.event,
        )))
    });
    let notice_input = on_input.clone();
    view()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(color::BG_0)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE_SUBTLE)
        .child(placement_header(placement, on_input))
        .child(dynamic(move || {
            let input = notice_input.clone();
            let frame = placement.get();
            let instance = frame.instance().clone();
            notice_slot(
                frame.notice().cloned(),
                Rc::new(move || {
                    // Dismissal is device-local chrome; it has no delivery to surface.
                    let _delivery = input(ShellInput::Chrome(ChromeInput::DismissNotice {
                        instance: instance.clone(),
                    }));
                }),
            )
        }))
        .child(view_tree(nodes, on_viewer))
        .child(dynamic(move || {
            placement_notice(&placement.get()).into_element()
        }))
}

fn placement_header(placement: ReadSignal<PlacementFrame>, on_input: InputSink) -> View {
    let placement_id = placement.get_untracked().id().to_owned();
    let focus_placement = placement_id.clone();
    hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .role(AccessibilityRole::Button)
        .label(format!("Focus placement {placement_id}"))
        .on_press(move |_: &PressEvent| {
            // Focus is device-local chrome; no delivery to surface.
            let _delivery = on_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: focus_placement.clone(),
            }));
        })
        .child(dynamic(move || {
            meta(placement_title(&placement.get())).into_element()
        }))
        .child(spacer())
        .child(dynamic(move || {
            meta(short_instance(placement.get().instance().as_str())).into_element()
        }))
}

fn placement_title(placement: &PlacementFrame) -> String {
    match placement.content() {
        PlacementContent::Ready { app, .. } => app.to_owned(),
        PlacementContent::FailedInstance { app, .. } => format!("{app} failed"),
        PlacementContent::AbsentInstance => "missing instance".to_owned(),
        PlacementContent::Incompatible { .. } => "incompatible UI".to_owned(),
        PlacementContent::Empty => "loading".to_owned(),
        // PP-30: interim copy per the 01-workspace TBD; no app-specific text.
        PlacementContent::Unavailable { .. } => "Viewer unavailable".to_owned(),
    }
}

fn placement_notice(placement: &PlacementFrame) -> View {
    match placement.content() {
        PlacementContent::Ready { .. } => view(),
        PlacementContent::Empty => {
            empty_state("Loading", "The viewer has not produced an accepted tree")
        }
        // TBD (01-workspace): PP-30 placeholder copy; the body stays empty.
        PlacementContent::Unavailable { .. } => empty_state("Viewer unavailable", ""),
        PlacementContent::AbsentInstance => empty_state(
            "Instance unavailable",
            "The placement remains while its directory record is absent",
        ),
        // WS-42: a failed pane keeps its last accepted content visible; the
        // header carries the failed label. Only a pane with no content left
        // falls back to the empty state.
        PlacementContent::FailedInstance { nodes, .. } if !nodes.is_empty() => view(),
        PlacementContent::FailedInstance { .. } => empty_state(
            "Instance failed",
            "The placement remains so the failure stays visible",
        ),
        PlacementContent::Incompatible { vocabulary_version } => empty_state(
            "Unsupported UI version",
            match *vocabulary_version {
                0 => "This viewer uses an unsupported UI vocabulary",
                _ => "This deck supports UI vocabulary 0",
            },
        ),
    }
}

fn short_instance(id: &str) -> String {
    id.chars().take(8).collect()
}

fn status_region(frame: Reactive<ShellFrame>, on_input: InputSink) -> View {
    let fragments = frame.clone();
    let link = frame.clone();
    status_bar(move || {
        let frame = link.get();
        let title = frame.title_bar();
        title.link().cloned().zip(title.status_copy())
    })
    .child(dynamic(move || {
        meta(fragment_count(frame.get().status_bar().len())).into_element()
    }))
    .child(spacer())
    .child(each(
        move || fragments.get().status_bar().to_vec(),
        |fragment: &ExtensionFragment| fragment.instance().as_str().to_owned(),
        move |fragment, _| extension_fragment(fragment, ShellSurface::StatusBar, on_input.clone()),
    ))
}

/// `1 fragment`, `2 fragments`.
fn fragment_count(count: usize) -> String {
    match count {
        1 => "1 fragment".to_owned(),
        count => format!("{count} fragments"),
    }
}

#[cfg(test)]
mod tests {
    use super::fragment_count;

    #[test]
    fn fragment_count_is_singular_only_for_one() {
        assert_eq!(fragment_count(0), "0 fragments");
        assert_eq!(fragment_count(1), "1 fragment");
        assert_eq!(fragment_count(2), "2 fragments");
    }
}
