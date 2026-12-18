//! Renders one workspace pane and the not-delivered notice.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px, transparent_black,
};
use lattice_deck_model::{ChromeInput, LinkMark, ShellInput, ShellSurface};

use crate::describe::glyph::{alert_glyph, link_glyph};
use crate::describe::notice::NoticeDesc;
use crate::describe::pane::{HeaderDesc, PaneBody, PaneBorder, PaneDesc};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::style::{body, element_id, glyph, hrow, meta};
use crate::render::tree::{SurfaceTarget, pane_surface, surface_name};
use crate::tokens::{color, focus, layout::HAIRLINE, opacity, radius, row, space};

/// One pane: state border, inset focus ring, header, notice, and content.
///
/// The `focus.pane` ring sits inside the pane border, so a state border never
/// hides it (components.md › Pane header).
pub(crate) fn pane(desc: &PaneDesc, worker_title: &str, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("pane:{}", desc.id);
    let target = SurfaceTarget {
        instance: desc.instance.clone(),
        surface: ShellSurface::Main,
        placement: Some(desc.id.clone()),
        focused: desc.focused,
    };
    let ring = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .border(px(focus::PANE_WIDTH))
        .border_color(transparent_black())
        .when(desc.focused, |ring| ring.border_color(color::ACCENT))
        .child(header(
            &desc.id,
            worker_title,
            &desc.header,
            desc.focused,
            ui,
        ))
        .children(
            desc.notice
                .as_ref()
                .map(|desc| notice(desc, ShellSurface::Main, ui)),
        )
        .child(pane_body(desc, &target, ui));
    div()
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_hidden()
        .bg(color::BG_0)
        .border(px(HAIRLINE))
        .border_color(match desc.border {
            PaneBorder::Plain => color::LINE_SUBTLE,
            PaneBorder::Stalled => color::STATUS_WAIT,
        })
        .child(ring)
}

fn pane_body(desc: &PaneDesc, target: &SurfaceTarget, ui: &mut Ui) -> Stateful<Div> {
    let body_selector = format!("pane-body:{}", desc.id);
    let focus_body = ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: desc.id.clone(),
    });
    let content = div()
        .id(element_id(body_selector.clone()))
        .debug_selector(move || body_selector.clone())
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .p(px(space::SP_3))
        .when(desc.dimmed, |content| {
            content.opacity(opacity::DISABLED_OPACITY)
        })
        .when(!desc.focused, |content| {
            content.on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
                let _delivery = view.emit(focus_body.clone(), cx);
            }))
        });
    match &desc.body {
        PaneBody::Tree(nodes) => content.child(pane_surface(nodes, target, ui)),
        PaneBody::Placeholder { title, detail } => content.child(empty_state(title, detail)),
    }
}

/// Header: state glyph, worker/app title, pane id, and stale link badge.
/// Pressing it focuses the placement.
fn header(
    id: &str,
    worker_title: &str,
    header: &HeaderDesc,
    focused: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selector = format!("header:{id}");
    let focus = ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: id.to_owned(),
    });
    let title_hue = if focused { color::FG } else { color::FG_MUTED };
    let state_glyph = header
        .state
        .or_else(|| header.link.map(|(mark, _)| mark))
        .unwrap_or_else(|| link_glyph(LinkMark::FilledDot));
    let label = if worker_title.is_empty() {
        header.title.clone()
    } else {
        format!("{worker_title} · {}", header.title)
    };
    hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .overflow_hidden()
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .cursor_pointer()
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Focus is device-local chrome; the model accepts or ignores it.
            let _delivery = view.emit(focus.clone(), cx);
        }))
        .child(glyph(state_glyph))
        .child(meta(label).text_color(title_hue))
        .child(div().flex_1())
        .child(meta(id.to_owned()))
        .children(header.link.map(|(mark, label)| {
            hrow(space::SP_1)
                .child(glyph(mark))
                .child(meta(label).text_color(color::FG_MUTED))
        }))
}

/// Not-delivered notice with `Dismiss` (FB-9, FB-13).
pub(crate) fn notice(desc: &NoticeDesc, surface_kind: ShellSurface, ui: &mut Ui) -> Div {
    let selector = format!(
        "dismiss:{}:{}",
        surface_name(surface_kind),
        desc.instance.as_str()
    );
    let dismiss = ShellInput::Chrome(ChromeInput::DismissNotice {
        instance: desc.instance.clone(),
    });
    hrow(space::SP_2)
        .flex_none()
        .m(px(space::SP_2))
        .px(px(space::SP_3))
        .py(px(space::SP_2))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_3))
        .child(glyph(alert_glyph()))
        .child(body(desc.copy.clone(), color::FG).min_w(px(0.0)).truncate())
        .child(
            meta(desc.labels.clone())
                .text_color(color::FG_MUTED)
                .flex_1()
                .min_w(px(0.0))
                .truncate(),
        )
        .child(
            styled_button(
                selector,
                "Dismiss",
                ButtonVariant::Ghost,
                row::ROW_SM,
                true,
                ui,
            )
            .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
                // Dismissal is device-local chrome; it has no delivery to surface.
                let _delivery = view.emit(dismiss.clone(), cx);
            })),
        )
}

/// Empty or platform state: the condition once plus a detail line (FB-21).
pub(crate) fn empty_state(title: &str, detail: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(space::SP_2))
        .p(px(space::SP_6))
        .child(body(title.to_owned(), color::FG_MUTED))
        .when(!detail.is_empty(), |state| {
            state.child(meta(detail.to_owned()))
        })
}
