use lattice_input_events::{InputEvent, InputEventRecord, decode_event};
use lattice_view_tree::{
    MAX_TREE_DEPTH, MAX_WIDGET_PROP_BYTES, Tone, TreeRowKind, ViewNode, ViewTree, Widget,
    encode_tree,
};

use crate::error::FilesError;
use crate::path::join_rel_path;
use crate::port::FsEntryKind;
use crate::runner::{METHOD_COLLAPSE, METHOD_EXPAND, METHOD_REFRESH, METHOD_SELECT};
use crate::state::{FilesState, decode_files_state};

const KEY_ROOT: &str = "files.root";
/// Extension root projected into the deck tools panel.
pub const KEY_TOOLS: &str = "@ext/tools";
/// Header row key inside `@ext/tools`.
pub const KEY_HEADER: &str = "files.header";
const KEY_TITLE: &str = "files.title";
const KEY_HEADER_SPACER: &str = "files.header.spacer";
/// Refresh button key inside header.
pub const KEY_REFRESH: &str = "files.refresh";
const KEY_LIST: &str = "files.list";
pub(crate) const KEY_ERROR: &str = "files.error";
pub(crate) const KEY_EMPTY: &str = "files.empty";
const KEY_TRUNCATED: &str = "files.truncated";
pub(crate) const FILES_MAX_VISIBLE_ROWS: usize = 240;

const ROW_KEY_PREFIX: &str = "files.row.";

/// One viewer-emitted action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesAction {
    method: &'static str,
    payload: Vec<u8>,
}

impl FilesAction {
    fn new(method: &'static str, payload: Vec<u8>) -> Self {
        Self { method, payload }
    }

    /// Action method segment.
    #[must_use]
    pub const fn method(&self) -> &'static str {
        self.method
    }

    /// Action payload bytes.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VisibleRow {
    path: String,
    name: String,
    kind: FsEntryKind,
    expanded: bool,
    depth: usize,
}

pub(crate) fn row_key(index: usize) -> String {
    format!("{ROW_KEY_PREFIX}{index}")
}

/// Pure viewer-side tree renderer and input router for `dev.lattice.files`.
pub struct ViewerLogic {
    state: FilesState,
}

impl ViewerLogic {
    /// Creates logic at the initial state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: FilesState::initial(),
        }
    }

    /// Loads committed canonical state bytes.
    ///
    /// # Errors
    ///
    /// [`FilesError::InvalidState`] when bytes violate the schema.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), FilesError> {
        self.state = decode_files_state(bytes)?;
        Ok(())
    }

    /// Canonical encoded [`ViewTree`] (vocabulary version 1).
    #[must_use]
    pub fn render(&self) -> Vec<u8> {
        encode_tree(&self.tree())
    }

    /// Decodes one input event record and returns zero or one actions.
    ///
    /// # Errors
    ///
    /// [`FilesError::InvalidInputEvent`] when event bytes fail validation.
    pub fn handle(&self, bytes: &[u8]) -> Result<Vec<FilesAction>, FilesError> {
        let record = decode_event(bytes).map_err(|_| FilesError::InvalidInputEvent)?;
        Ok(self.handle_record(&record))
    }

    /// Maps one decoded input event into zero or one actions.
    #[must_use]
    pub fn handle_record(&self, record: &InputEventRecord) -> Vec<FilesAction> {
        let InputEvent::Press = &record.event else {
            return Vec::new();
        };
        if record.key == KEY_REFRESH {
            return vec![FilesAction::new(METHOD_REFRESH, Vec::new())];
        }
        let Some(index) = record
            .key
            .strip_prefix(ROW_KEY_PREFIX)
            .and_then(|suffix| suffix.parse::<usize>().ok())
        else {
            return Vec::new();
        };
        let (rows, _) = self.visible_rows();
        let Some(row) = rows.get(index) else {
            return Vec::new();
        };
        let method = match (row.kind, row.expanded) {
            (FsEntryKind::Dir, true) => METHOD_COLLAPSE,
            (FsEntryKind::Dir, false) => METHOD_EXPAND,
            (FsEntryKind::File | FsEntryKind::Symlink, _) => METHOD_SELECT,
        };
        vec![FilesAction::new(method, row.path.as_bytes().to_vec())]
    }

    /// Builds the v1 `ViewTree` projecting the file tree into `@ext/tools`.
    #[must_use]
    pub fn tree(&self) -> ViewTree {
        let mut nodes = header_nodes();
        if let Some(error) = self.state.error() {
            nodes.push(node(
                KEY_ERROR,
                Some(KEY_LIST),
                Widget::Text {
                    text: format!("! {error}"),
                    tone: Tone::Accent,
                },
            ));
        }
        let (rows, rows_truncated) = self.visible_rows();
        if rows.is_empty() && self.state.error().is_none() {
            nodes.push(node(
                KEY_EMPTY,
                Some(KEY_LIST),
                Widget::Text {
                    text: "Empty project".to_owned(),
                    tone: Tone::Muted,
                },
            ));
        }
        for (index, row) in rows.iter().enumerate() {
            let selected = self.state.selected() == Some(row.path.as_str());
            nodes.push(tree_row_node(index, row, selected));
        }
        if rows_truncated {
            nodes.push(node(
                KEY_TRUNCATED,
                Some(KEY_LIST),
                Widget::Text {
                    text: "... truncated".to_owned(),
                    tone: Tone::Muted,
                },
            ));
        }
        ViewTree {
            vocabulary_version: 1,
            nodes,
        }
    }

    fn visible_rows(&self) -> (Vec<VisibleRow>, bool) {
        let mut out = Vec::new();
        let mut truncated = false;
        self.collect_dir("", 0, &mut out, &mut truncated);
        (out, truncated)
    }

    fn collect_dir(
        &self,
        dir: &str,
        depth: usize,
        out: &mut Vec<VisibleRow>,
        truncated: &mut bool,
    ) {
        let Some(snapshot) = self.state.dirs().get(dir) else {
            return;
        };
        if snapshot.truncated {
            *truncated = true;
        }
        for entry in &snapshot.entries {
            if out.len() >= FILES_MAX_VISIBLE_ROWS {
                *truncated = true;
                return;
            }
            let Ok(path) = join_rel_path(dir, &entry.name) else {
                continue;
            };
            let expanded = entry.kind == FsEntryKind::Dir
                && self.state.expanded().iter().any(|item| item == &path);
            out.push(VisibleRow {
                path: path.clone(),
                name: entry.name.clone(),
                kind: entry.kind,
                expanded,
                depth,
            });
            if expanded && depth < 16 {
                self.collect_dir(&path, depth + 1, out, truncated);
            }
        }
    }
}

impl Default for ViewerLogic {
    fn default() -> Self {
        Self::new()
    }
}

fn tree_row_node(index: usize, row: &VisibleRow, selected: bool) -> ViewNode {
    let kind = match row.kind {
        FsEntryKind::Dir => TreeRowKind::Dir {
            expanded: row.expanded,
        },
        FsEntryKind::Symlink => TreeRowKind::Symlink,
        FsEntryKind::File => TreeRowKind::File,
    };
    let depth = u8::try_from(row.depth.min(MAX_TREE_DEPTH)).unwrap_or(16);
    node(
        &row_key(index),
        Some(KEY_LIST),
        Widget::TreeRow {
            label: truncate_label(&row.name),
            depth,
            kind,
            selected,
            dirty: false,
            enabled: true,
        },
    )
}

fn truncate_label(name: &str) -> String {
    if name.len() <= MAX_WIDGET_PROP_BYTES {
        return name.to_owned();
    }
    let keep = MAX_WIDGET_PROP_BYTES.saturating_sub(3);
    let end = name.floor_char_boundary(keep);
    format!("{}...", &name[..end])
}

fn header_nodes() -> Vec<ViewNode> {
    vec![
        node(KEY_ROOT, None, Widget::Column { gap: 1, grow: true }),
        node(
            KEY_TOOLS,
            Some(KEY_ROOT),
            Widget::Column { gap: 1, grow: true },
        ),
        node(
            KEY_HEADER,
            Some(KEY_TOOLS),
            Widget::Row {
                gap: 2,
                grow: false,
            },
        ),
        node(
            KEY_TITLE,
            Some(KEY_HEADER),
            Widget::Text {
                text: "Files".to_owned(),
                tone: Tone::Default,
            },
        ),
        node(
            KEY_HEADER_SPACER,
            Some(KEY_HEADER),
            Widget::Row { gap: 0, grow: true },
        ),
        button(KEY_REFRESH, KEY_HEADER, "↻"),
        node(
            KEY_LIST,
            Some(KEY_TOOLS),
            Widget::Column { gap: 1, grow: true },
        ),
    ]
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn button(key: &str, parent: &str, label: &str) -> ViewNode {
    node(
        key,
        Some(parent),
        Widget::Button {
            label: label.to_owned(),
            enabled: true,
        },
    )
}
