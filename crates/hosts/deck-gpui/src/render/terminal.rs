//! GPUI rendering of the v1 `Lines` and `Terminal` widgets.
//!
//! Terminal colors come from the design tokens or data-derived `Tone::Rgb`
//! values, and cell dimensions derive from the protocol `font_size` (TSET-1).
//! Attribute weight/alpha and the cursor bar width are terminal attribute data,
//! not UI design tokens; everything else uses `crate::tokens`.

use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent, MouseMoveEvent,
    ParentElement, Role, ScrollEvent, Stateful, StatefulInteractiveElement, Styled, canvas, div,
    px,
};
use lattice_view_tree::CursorShape;

use crate::describe::selection::SelectionSpan;
use crate::describe::terminal::{Attrs, CellDesc, CursorDesc, LinesDesc, TerminalDesc};
use crate::describe::text_batch::{dimmed, text_batches};
use crate::describe::tree::NodeDesc;
use crate::render::Ui;
use crate::render::cell_paint::{Ink, PaintCell, cell_canvas};
use crate::render::cell_text::{TextMetrics, text_canvas};
use crate::render::ime;
use crate::render::style::element_id;
use crate::render::tree::{SurfaceTarget, surface_name};
use crate::tokens::{color, layout::HAIRLINE};
use crate::view::terminal_drag::listen_for_drag;
use crate::view::terminal_state::{CellCount, TerminalInputTarget, TerminalMeasurement};

struct GridSpec<'a> {
    cols: u32,
    rows: u32,
    font_size: u32,
    cell_w: f32,
    cell_h: f32,
    cells: &'a [CellDesc],
    cursor: Option<&'a CursorDesc>,
    selection: &'a [SelectionSpan],
}

impl GridSpec<'_> {
    fn cell_x(&self, col: u32) -> f32 {
        col as f32 * self.cell_w
    }

    fn cell_y(&self, row: u32) -> f32 {
        row as f32 * self.cell_h
    }

    /// The text of `cells`, at their place in the grid.
    fn text(&self, cells: &[CellDesc]) -> impl IntoElement + use<> {
        let metrics = TextMetrics {
            font_size: self.font_size as f32,
            cell_w: self.cell_w,
            cell_h: self.cell_h,
        };
        text_canvas(text_batches(cells), metrics)
    }
}

/// Renders one focusable `Terminal` node.
pub(crate) fn terminal(
    desc: &NodeDesc,
    terminal: &TerminalDesc,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope = target.scope(desc);
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let input = TerminalInputTarget {
        scope: scope.clone(),
        instance: target.instance.clone(),
        surface: target.surface,
        key: desc.key.clone(),
        placement: target.placement.clone(),
    };
    ui.inputs.terminals.sync(
        &input,
        target.focused,
        CellCount {
            cols: terminal.cols,
            rows: terminal.rows,
        },
    );
    let viewport = terminal.viewport.as_ref();
    ui.inputs.terminals.set_viewport(
        &input.scope,
        viewport.map(|viewport| !viewport.selection.is_empty()),
    );
    let measurement = measurement_canvas(terminal, &input, ui);
    let grid = terminal_grid(terminal);
    let text_input = ime::terminal_layer(&input, terminal, &focus, ui);
    let root = div()
        .id(element_id(scope))
        .debug_selector(|| selector)
        .role(Role::Group)
        .aria_label("Terminal")
        .track_focus(&focus)
        .cursor_text()
        .relative()
        .flex()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .min_w(px(0.0))
        .min_h(px(0.0))
        .w_full()
        .overflow_hidden()
        .bg(color::BG_0)
        .child(measurement)
        .child(grid)
        .child(text_input);
    with_terminal_listeners(root, input, ui)
}

/// The painted grid of a terminal, with its cursor and selection.
fn terminal_grid(terminal: &TerminalDesc) -> impl IntoElement + use<> {
    let viewport = terminal.viewport.as_ref();
    grid(GridSpec {
        cols: terminal.cols,
        rows: terminal.rows,
        font_size: terminal.font_size,
        cell_w: terminal.cell_w,
        cell_h: terminal.cell_h,
        cells: &terminal.cells,
        cursor: Some(&terminal.cursor),
        selection: viewport.map_or(&[], |viewport| &viewport.selection),
    })
}

fn with_terminal_listeners(
    root: Stateful<Div>,
    input: TerminalInputTarget,
    ui: &mut Ui,
) -> Stateful<Div> {
    let key_target = input.clone();
    let down_target = input.clone();
    let move_target = input.clone();
    let scroll_target = input.clone();
    root.on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
        view.terminal_key_down(&key_target, event, cx);
    }))
    .on_any_mouse_down(
        ui.cx
            .listener(move |view, event: &MouseDownEvent, window, cx| {
                view.terminal_mouse_down(&down_target, event, window, cx);
            }),
    )
    .on_mouse_move(ui.cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
        view.terminal_mouse_move(&move_target, event, cx);
    }))
    .on_scroll(ui.cx.listener(move |view, event: &ScrollEvent, _, cx| {
        view.terminal_mouse_scroll(&scroll_target, event, cx);
    }))
}
/// Renders one non-interactive `Lines` node.
pub(crate) fn lines(
    desc: &NodeDesc,
    lines: &LinesDesc,
    target: &SurfaceTarget,
    _ui: &mut Ui,
) -> Stateful<Div> {
    let scope = target.scope(desc);
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let grid = grid(GridSpec {
        cols: lines.cols,
        rows: lines.rows,
        font_size: lines.font_size,
        cell_w: lines.cell_w,
        cell_h: lines.cell_h,
        cells: &lines.cells,
        cursor: None,
        selection: &[],
    });
    div()
        .id(element_id(scope))
        .debug_selector(|| selector)
        .relative()
        .flex()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .min_w(px(0.0))
        .min_h(px(0.0))
        .w_full()
        .overflow_hidden()
        .child(grid)
}

fn measurement_canvas(
    terminal: &TerminalDesc,
    target: &TerminalInputTarget,
    ui: &mut Ui,
) -> AnyElement {
    let entity = ui.cx.entity();
    let view = entity.clone();
    let scope = target.scope.clone();
    let target = target.clone();
    let font_size = terminal.font_size;
    let cell_w = terminal.cell_w;
    let cell_h = terminal.cell_h;
    let cols = terminal.cols;
    let rows = terminal.rows;
    canvas(
        move |bounds, _window, cx| {
            let measurement = TerminalMeasurement {
                origin_x: bounds.origin.x.as_f32(),
                origin_y: bounds.origin.y.as_f32(),
                width: bounds.size.width.as_f32(),
                height: bounds.size.height.as_f32(),
                font_size,
                cell_w,
                cell_h,
                cols,
                rows,
            };
            let target = target.clone();
            cx.defer(move |cx| {
                entity.update(cx, |view, cx| {
                    view.terminal_measured(&target, measurement, cx);
                });
            });
        },
        move |_, (), window, _| listen_for_drag(&view, &scope, window),
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn grid(spec: GridSpec<'_>) -> Div {
    let width = spec.cell_x(spec.cols);
    let height = spec.cell_y(spec.rows);
    let mut grid = div().absolute().top_0().left_0().w(px(width)).h(px(height));
    let painted = spec
        .cells
        .iter()
        .filter_map(|cell| PaintCell::of(cell, dimmed(cell.fg, cell.attrs)))
        .chain(spec.selection.iter().map(PaintCell::selection))
        .collect();
    grid = grid
        .child(cell_canvas(painted, spec.cell_w, spec.cell_h))
        .child(spec.text(spec.cells));
    if let Some(cursor) = spec.cursor
        && let Some(element) = cursor_element(cursor, &spec)
    {
        grid = grid.child(element);
    }
    grid
}

fn cursor_element(cursor: &CursorDesc, spec: &GridSpec<'_>) -> Option<Div> {
    if !cursor.visible {
        return None;
    }
    let left = spec.cell_x(cursor.col);
    let top = spec.cell_y(cursor.row);
    let width = cursor.width.max(1) as f32 * spec.cell_w;
    match cursor.resolved_shape() {
        CursorShape::Default | CursorShape::Block => Some(block_cursor(cursor, spec)),
        CursorShape::Underline => Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(spec.cell_h))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px((spec.cell_h - HAIRLINE).max(0.0)))
                        .w_full()
                        .h(px(HAIRLINE))
                        .bg(color::ACCENT),
                ),
        ),
        CursorShape::Bar => Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(HAIRLINE))
                .h(px(spec.cell_h))
                .bg(color::ACCENT),
        ),
    }
}

fn block_cursor(cursor: &CursorDesc, spec: &GridSpec<'_>) -> Div {
    let cell = cursor_cell(cursor, spec).map(inverted);
    if let Some(shape) = cell.as_ref().and_then(|cell| cursor_shape_cell(cell, spec)) {
        return shape;
    }
    let width = cursor.width.max(1) as f32 * spec.cell_w;
    let block = div()
        .absolute()
        .left(px(spec.cell_x(cursor.col)))
        .top(px(spec.cell_y(cursor.row)))
        .w(px(width))
        .h(px(spec.cell_h))
        .bg(color::ACCENT);
    let text = cell
        .filter(|cell| cell.text != " ")
        .map(|cell| spec.text(&[cell]));
    div().absolute().inset_0().child(block).children(text)
}

/// `cell` in the colors under a block cursor.
fn inverted(cell: &CellDesc) -> CellDesc {
    CellDesc {
        fg: color::ACCENT_INK,
        attrs: Attrs {
            dim: false,
            ..cell.attrs
        },
        ..cell.clone()
    }
}

/// The block cursor over a box or block character: the grid canvas geometry
/// again, in the inverted colors, so it lines up with the neighbour cells.
fn cursor_shape_cell(cell: &CellDesc, spec: &GridSpec<'_>) -> Option<Div> {
    let painted = PaintCell {
        row: cell.row,
        col: cell.col,
        width: cell.width,
        bg: Some(color::ACCENT),
        ink: Some(Ink::of(cell, cell.fg)?),
    };
    let canvas = cell_canvas(vec![painted], spec.cell_w, spec.cell_h);
    // The underline comes from the same text canvas as outside the cursor.
    let text = spec.text(std::slice::from_ref(cell));
    Some(div().absolute().inset_0().child(canvas).child(text))
}

fn cursor_cell<'a>(cursor: &CursorDesc, spec: &'a GridSpec<'a>) -> Option<&'a CellDesc> {
    spec.cells
        .iter()
        .find(|cell| cell.row == cursor.row && cell.col == cursor.col)
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
