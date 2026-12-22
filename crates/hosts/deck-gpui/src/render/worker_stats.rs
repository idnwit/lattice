//! Worker stats widget of the worker card and the collapsed rail
//! (`components.md › Worker stats widget`).

use gpui::{
    AnyElement, Bounds, ClickEvent, Div, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, Point, Rgba, Role, Stateful, StatefulInteractiveElement, Styled, canvas,
    div, point, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::WorkerRailEntry;

use crate::describe::worker_stats::{
    DiskRowDesc, UsageDesc, UsageLevel, WorkerStatsDesc, describe_worker_stats,
};
use crate::render::Ui;
use crate::render::style::{element_id, focus_ring, glyph, hrow, meta, typed};
use crate::tokens::{color, icon, layout::HAIRLINE, radius, row, space, typo};

/// Focus scope and debug selector of the widget row, which toggles the disk list.
pub(crate) const STATS_TOGGLE_SCOPE: &str = "chrome:worker-stats";
/// Debug selector of the row caret.
pub(crate) const STATS_CARET_SELECTOR: &str = "chrome:worker-stats-caret";
/// Debug selector of the expanded disk list.
pub(crate) const STATS_DISKS_SELECTOR: &str = "chrome:worker-stats-disks";
/// Debug selector of the truncated note row.
pub(crate) const STATS_TRUNCATED_SELECTOR: &str = "chrome:worker-stats-truncated";
/// Debug selector of the collapsed rail tile.
pub(crate) const RAIL_METRICS_SELECTOR: &str = "chrome:rail-metrics";
/// Rows shown before the disk list scrolls (`components.md › Worker stats widget`).
const VISIBLE_DISK_ROWS: f32 = 8.0;
/// Gap between a value and its mark.
const MARK_GAP: f32 = space::SP_1 / 2.0;
// TBD: what is the truncated-note copy (06-worker-stats.md)?
/// Interim truncated-note copy, the same as the stats viewer.
const TRUNCATED_COPY: &str = "Disk list truncated";

/// Position on the 16-point icon grid.
type GridPoint = (f32, f32);
/// One icon arc: start, end, and sweep direction.
type IconArc = (GridPoint, GridPoint, bool);

/// The three metrics of the widget.
#[derive(Clone, Copy)]
enum Metric {
    Cpu,
    Mem,
    Disk,
}

impl Metric {
    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Mem => "mem",
            Self::Disk => "disk",
        }
    }

    /// Icon strokes as polylines on the 16-point icon grid.
    fn strokes(self) -> &'static [&'static [GridPoint]] {
        match self {
            Self::Cpu => &[
                &[
                    (4.0, 4.0),
                    (12.0, 4.0),
                    (12.0, 12.0),
                    (4.0, 12.0),
                    (4.0, 3.25),
                ],
                &[(6.0, 1.0), (6.0, 4.0)],
                &[(10.0, 1.0), (10.0, 4.0)],
                &[(6.0, 12.0), (6.0, 15.0)],
                &[(10.0, 12.0), (10.0, 15.0)],
                &[(1.0, 6.0), (4.0, 6.0)],
                &[(1.0, 10.0), (4.0, 10.0)],
                &[(12.0, 6.0), (15.0, 6.0)],
                &[(12.0, 10.0), (15.0, 10.0)],
            ],
            Self::Mem => &[
                &[
                    (1.0, 4.0),
                    (15.0, 4.0),
                    (15.0, 11.0),
                    (1.0, 11.0),
                    (1.0, 3.25),
                ],
                &[(4.0, 11.0), (4.0, 14.0)],
                &[(8.0, 11.0), (8.0, 14.0)],
                &[(12.0, 11.0), (12.0, 14.0)],
            ],
            Self::Disk => &[&[(2.0, 4.0), (2.0, 12.0)], &[(14.0, 4.0), (14.0, 12.0)]],
        }
    }

    /// Icon arcs of the disk cylinder on the same grid.
    fn arcs(self) -> &'static [IconArc] {
        match self {
            Self::Cpu | Self::Mem => &[],
            Self::Disk => &[
                ((2.0, 4.0), (14.0, 4.0), true),
                ((2.0, 4.0), (14.0, 4.0), false),
                ((2.0, 12.0), (14.0, 12.0), false),
            ],
        }
    }
}

/// Widget row plus, when expanded, the disk list.
pub(crate) fn worker_stats(entry: &WorkerRailEntry, ui: &mut Ui) -> Div {
    let desc = describe_worker_stats(entry.telemetry());
    let expanded = ui.stats_expanded;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .child(summary_row(&desc, expanded, ui))
        .when(expanded, |widget| widget.child(disk_list(&desc)))
}

fn summary_row(desc: &WorkerStatsDesc, expanded: bool, ui: &mut Ui) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(STATS_TOGGLE_SCOPE, ui.cx);
    hrow(space::SP_2)
        .id(element_id(STATS_TOGGLE_SCOPE))
        .debug_selector(|| STATS_TOGGLE_SCOPE.to_owned())
        .role(Role::Button)
        .aria_label(desc.aria())
        .aria_expanded(expanded)
        .track_focus(&focus)
        .focus(focus_ring)
        .flex_none()
        .h(px(row::ROW_SM))
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.toggle_stats_expanded(cx);
        }))
        .child(stat(Metric::Cpu, &desc.cpu))
        .child(stat(Metric::Mem, &desc.mem))
        .child(stat(Metric::Disk, &desc.disk))
        .child(
            div()
                .ml_auto()
                .debug_selector(|| STATS_CARET_SELECTOR.to_owned())
                .flex_none()
                .child(meta(if expanded { "▾" } else { "▸" })),
        )
}

fn stat(metric: Metric, usage: &UsageDesc) -> Div {
    let value = hrow(space::SP_1)
        .flex_none()
        .child(metric_icon(metric, usage.level.hue()))
        .child(percent(usage));
    hrow(MARK_GAP).flex_none().child(value).children(level_mark(
        "chrome:worker-stats",
        metric.name(),
        usage.level,
    ))
}

fn percent(usage: &UsageDesc) -> Div {
    typed(usage.text.clone(), typo::MONO_META, usage.level.hue()).flex_none()
}

/// Level mark; its debug selector ends in the level name.
fn level_mark(scope: &str, name: &str, level: UsageLevel) -> Option<Div> {
    let mark = level.mark()?;
    let suffix = if level == UsageLevel::Critical {
        "critical"
    } else {
        "high"
    };
    let selector = format!("{scope}-{name}-{suffix}");
    Some(glyph(mark).debug_selector(move || selector))
}

fn disk_list(desc: &WorkerStatsDesc) -> Stateful<Div> {
    let rows = desc.disks.iter().enumerate().map(disk_row);
    div()
        .id(element_id(STATS_DISKS_SELECTOR))
        .debug_selector(|| STATS_DISKS_SELECTOR.to_owned())
        .flex()
        .flex_col()
        .flex_none()
        .max_h(px(row::ROW_XS * VISIBLE_DISK_ROWS))
        .overflow_y_scroll()
        .border_t(px(HAIRLINE))
        .border_color(color::LINE)
        .children(rows)
        .when(desc.disks_truncated, |list| {
            list.child(
                hrow(space::SP_2)
                    .debug_selector(|| STATS_TRUNCATED_SELECTOR.to_owned())
                    .flex_none()
                    .h(px(row::ROW_XS))
                    .child(meta(TRUNCATED_COPY)),
            )
        })
}

fn disk_row((index, disk): (usize, &DiskRowDesc)) -> Stateful<Div> {
    let selector = format!("chrome:worker-stats-disk-{index}");
    hrow(space::SP_2)
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .aria_label(format!("{} {}", disk.mount, disk.usage.text))
        .flex_none()
        .h(px(row::ROW_XS))
        .child(
            typed(disk.mount.clone(), typo::MONO_META, color::FG_TERM)
                .flex_1()
                .min_w(px(0.0))
                .truncate(),
        )
        .children(level_mark(
            "chrome:worker-stats-disk",
            &index.to_string(),
            disk.usage.level,
        ))
        .child(percent(&disk.usage))
}

/// Collapsed-rail tile with the same three values, stacked (WSTAT-28).
pub(crate) fn rail_metrics_tile(workers: &[WorkerRailEntry]) -> Stateful<Div> {
    let active = workers.iter().find(|entry| entry.active());
    let desc = active.map(|entry| describe_worker_stats(entry.telemetry()));
    let aria = active.zip(desc.as_ref()).map_or_else(
        || "Worker metrics unavailable".to_owned(),
        |(entry, desc)| format!("{} · {}", entry.title(), desc.aria()),
    );
    let tile = div()
        .id(element_id(RAIL_METRICS_SELECTOR))
        .debug_selector(|| RAIL_METRICS_SELECTOR.to_owned())
        .aria_label(aria)
        .flex()
        .flex_col()
        .flex_none()
        .w(px(row::ROW_KEY))
        .py(px(space::SP_1))
        .gap(px(space::SP_1))
        .items_center()
        .rounded(px(radius::R_6))
        .bg(color::BG_0)
        .border(px(HAIRLINE))
        .border_color(color::LINE);
    let Some(desc) = desc else {
        return tile.child(meta("—"));
    };
    tile.child(rail_stat(Metric::Cpu, &desc.cpu))
        .child(rail_stat(Metric::Mem, &desc.mem))
        .child(rail_stat(Metric::Disk, &desc.disk))
}

fn rail_stat(metric: Metric, usage: &UsageDesc) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .child(
            hrow(MARK_GAP)
                .child(metric_icon(metric, usage.level.hue()))
                .children(level_mark(
                    RAIL_METRICS_SELECTOR,
                    metric.name(),
                    usage.level,
                )),
        )
        .child(percent(usage))
}

/// Metric icon: `tokens.md › Icons` strokes scaled from the 16-point grid.
fn metric_icon(metric: Metric, hue: Rgba) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            if let Ok(path) = icon_path(metric, bounds).build() {
                window.paint_path(path, hue);
            }
        },
    )
    .flex_none()
    .size(px(space::SP_3))
    .into_any_element()
}

fn icon_path(metric: Metric, bounds: Bounds<Pixels>) -> PathBuilder {
    let scale = bounds.size.width.as_f32() / icon::GRID;
    let at = |(x, y): GridPoint| -> Point<Pixels> {
        point(
            bounds.origin.x + px(x * scale),
            bounds.origin.y + px(y * scale),
        )
    };
    let mut path = PathBuilder::stroke(px(icon::STROKE * scale));
    for stroke in metric.strokes() {
        let mut points = stroke.iter().copied().map(at);
        if let Some(start) = points.next() {
            path.move_to(start);
        }
        for next in points {
            path.line_to(next);
        }
    }
    let radii = point(px(6.0 * scale), px(2.25 * scale));
    for (from, to, sweep) in metric.arcs() {
        path.move_to(at(*from));
        path.arc_to(radii, px(0.0), false, *sweep, at(*to));
    }
    path
}
