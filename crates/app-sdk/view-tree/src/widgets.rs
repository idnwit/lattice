use crate::bounds::{
    MAX_HOST_VIEW_KIND_BYTES, MAX_HOST_VIEW_PAYLOAD_BYTES, MAX_LINES, MAX_RUN_TEXT_BYTES,
    MAX_TERMINAL_COLS, MAX_TERMINAL_FONT_SIZE, MAX_TERMINAL_ROWS, MAX_TEXT_BYTES, MAX_TREE_DEPTH,
    MAX_WIDGET_PROP_BYTES, MIN_TERMINAL_FONT_SIZE,
};
use crate::cell::cells;
use crate::error::ViewTreeError;
use crate::types::{CellRange, Line, Run, Tone, Widget};

pub(crate) fn validate_widget(
    widget: &Widget,
    vocabulary_version: u32,
) -> Result<(), ViewTreeError> {
    if vocabulary_version == 0 && is_v1_widget(widget) {
        return Err(ViewTreeError::Decode);
    }
    match widget {
        Widget::Column { .. } | Widget::Row { .. } => Ok(()),
        Widget::Text { text, tone } => validate_text(text, *tone, vocabulary_version),
        Widget::Button { label, .. } => validate_prop(label),
        Widget::Input { placeholder, .. } => validate_prop(placeholder),
        Widget::Lines { lines } => validate_lines_widget(lines),
        Widget::Terminal {
            cols,
            rows,
            lines,
            cursor,
            font_size,
        } => validate_terminal(*cols, *rows, lines, cursor, *font_size),
        Widget::HostView { view } => validate_host_view(view),
        Widget::TreeRow { label, depth, .. } => validate_tree_row(label, *depth),
        Widget::TerminalView {
            cols,
            rows,
            lines,
            cursor,
            font_size,
            scrolled_rows,
            new_rows,
            selection,
        } => {
            validate_terminal(*cols, *rows, lines, cursor, *font_size)?;
            validate_viewport(*cols, *rows, *scrolled_rows, *new_rows, *selection)
        }
    }
}

fn is_v1_widget(widget: &Widget) -> bool {
    matches!(
        widget,
        Widget::Lines { .. }
            | Widget::Terminal { .. }
            | Widget::HostView { .. }
            | Widget::TreeRow { .. }
            | Widget::TerminalView { .. }
    )
}

fn validate_tree_row(label: &str, depth: u8) -> Result<(), ViewTreeError> {
    validate_prop(label)?;
    if usize::from(depth) > MAX_TREE_DEPTH {
        return Err(ViewTreeError::Bound {
            what: "tree-row-depth",
        });
    }
    Ok(())
}

fn validate_prop(value: &str) -> Result<(), ViewTreeError> {
    if value.len() > MAX_WIDGET_PROP_BYTES {
        return Err(ViewTreeError::Bound {
            what: "widget-prop-bytes",
        });
    }
    Ok(())
}

fn validate_text(text: &str, tone: Tone, vocabulary_version: u32) -> Result<(), ViewTreeError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(ViewTreeError::Bound { what: "text-bytes" });
    }
    if vocabulary_version == 0 && !is_v0_tone(tone) {
        return Err(ViewTreeError::Decode);
    }
    validate_tone(tone, false)
}

fn is_v0_tone(tone: Tone) -> bool {
    matches!(tone, Tone::Default | Tone::Muted)
}

fn validate_tone(tone: Tone, allow_rgb: bool) -> Result<(), ViewTreeError> {
    match tone {
        Tone::Default | Tone::Muted | Tone::Term | Tone::Dim | Tone::Accent | Tone::Base => Ok(()),
        Tone::Ansi(index) if index <= 15 => Ok(()),
        Tone::Ansi(_) => Err(ViewTreeError::InvalidTone),
        Tone::Rgb { .. } if allow_rgb => Ok(()),
        Tone::Rgb { .. } => Err(ViewTreeError::InvalidTone),
    }
}

fn validate_lines_widget(lines: &[Line]) -> Result<(), ViewTreeError> {
    if lines.len() > MAX_LINES {
        return Err(ViewTreeError::Bound { what: "lines" });
    }
    for line in lines {
        validate_line(line, None)?;
    }
    Ok(())
}

fn validate_line(line: &Line, max_width: Option<u32>) -> Result<u32, ViewTreeError> {
    let mut width = 0_u32;
    let mut previous: Option<(&Tone, &Option<Tone>, u8)> = None;
    for run in &line.runs {
        width = width.saturating_add(validate_run(run)?);
        let style = (&run.tone, &run.bg, run.attrs);
        if previous.as_ref() == Some(&style) {
            return Err(ViewTreeError::AdjacentRuns);
        }
        previous = Some(style);
    }
    if max_width.is_some_and(|limit| width > limit) {
        return Err(ViewTreeError::InvalidTerminal { what: "line-width" });
    }
    Ok(width)
}

fn validate_run(run: &Run) -> Result<u32, ViewTreeError> {
    if run.text.is_empty() {
        return Err(ViewTreeError::RunEmpty);
    }
    if run.text.len() > MAX_RUN_TEXT_BYTES {
        return Err(ViewTreeError::Bound {
            what: "run-text-bytes",
        });
    }
    if run.attrs & 0xF0 != 0 {
        return Err(ViewTreeError::InvalidAttrs);
    }
    validate_tone(run.tone, true)?;
    if let Some(bg) = run.bg {
        validate_tone(bg, true)?;
    }
    let clusters = cells(&run.text)?;
    if clusters.is_empty() {
        return Err(ViewTreeError::InvalidRun { what: "no-cells" });
    }
    let mut width = 0_u32;
    let mut covered = 0_usize;
    for cluster in &clusters {
        let next = covered.saturating_add(cluster.text().len());
        if run.text.get(covered..next) != Some(cluster.text()) {
            return Err(ViewTreeError::InvalidRun {
                what: "not-concatenation",
            });
        }
        covered = next;
        width = width.saturating_add(u32::from(cluster.width()));
    }
    if covered != run.text.len() {
        return Err(ViewTreeError::InvalidRun {
            what: "not-concatenation",
        });
    }
    Ok(width)
}

fn validate_terminal(
    cols: u32,
    rows: u32,
    lines: &[Line],
    cursor: &crate::types::TerminalCursor,
    font_size: u32,
) -> Result<(), ViewTreeError> {
    if cols == 0 || cols > MAX_TERMINAL_COLS {
        return Err(ViewTreeError::Bound {
            what: "terminal-cols",
        });
    }
    if rows == 0 || rows > MAX_TERMINAL_ROWS {
        return Err(ViewTreeError::Bound {
            what: "terminal-rows",
        });
    }
    if lines.len() != usize::try_from(rows).unwrap_or(usize::MAX) {
        return Err(ViewTreeError::InvalidTerminal { what: "line-rows" });
    }
    for line in lines {
        validate_line(line, Some(cols))?;
    }
    if cursor.row >= rows || cursor.col >= cols {
        return Err(ViewTreeError::InvalidTerminal { what: "cursor" });
    }
    if !(MIN_TERMINAL_FONT_SIZE..=MAX_TERMINAL_FONT_SIZE).contains(&font_size) {
        return Err(ViewTreeError::InvalidTerminal { what: "font-size" });
    }
    Ok(())
}

fn validate_viewport(
    cols: u32,
    rows: u32,
    scrolled_rows: u32,
    new_rows: u32,
    selection: Option<CellRange>,
) -> Result<(), ViewTreeError> {
    if scrolled_rows == 0 && new_rows != 0 {
        return Err(ViewTreeError::InvalidTerminal { what: "new-rows" });
    }
    let Some(range) = selection else {
        return Ok(());
    };
    let inside = range.start_row < rows
        && range.end_row < rows
        && range.start_col <= cols
        && range.end_col <= cols;
    let ordered = (range.start_row, range.start_col) < (range.end_row, range.end_col);
    if !inside || !ordered {
        return Err(ViewTreeError::InvalidTerminal { what: "selection" });
    }
    Ok(())
}

fn validate_host_view(view: &crate::types::HostView) -> Result<(), ViewTreeError> {
    if view.kind.len() > MAX_HOST_VIEW_KIND_BYTES {
        return Err(ViewTreeError::Bound {
            what: "host-view-kind-bytes",
        });
    }
    let mut bytes = view.kind.bytes();
    let Some(first) = bytes.next() else {
        return Err(ViewTreeError::InvalidHostViewKind);
    };
    if !first.is_ascii_lowercase() {
        return Err(ViewTreeError::InvalidHostViewKind);
    }
    if !bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_') {
        return Err(ViewTreeError::InvalidHostViewKind);
    }
    if view.payload.len() > MAX_HOST_VIEW_PAYLOAD_BYTES {
        return Err(ViewTreeError::Bound {
            what: "host-view-payload-bytes",
        });
    }
    Ok(())
}
