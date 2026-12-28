//! A viewer wired to the real runner logic, with no host.

use lattice_input_events::{InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton};
use lattice_view_tree::{CellRange, Widget};

use crate::runner::RunnerLogic;
use crate::viewer::{KEY_TERMINAL, Outputs, ViewerAction, ViewerLogic, ViewerQuery};

pub(super) const NONE: [bool; 4] = [false; 4];
pub(super) const SHIFT: [bool; 4] = [true, false, false, false];
pub(super) const META: [bool; 4] = [false, false, false, true];

/// What the shown widget says.
#[derive(Debug)]
pub(super) struct View {
    pub(super) lines: Vec<String>,
    pub(super) scrolled_rows: u32,
    pub(super) new_rows: u32,
    pub(super) selection: Option<CellRange>,
    pub(super) cursor_visible: bool,
    pub(super) font_size: u32,
}

pub(super) struct Lab {
    pub(super) runner: RunnerLogic,
    pub(super) viewer: ViewerLogic,
    pub(super) query: Option<ViewerQuery>,
    pub(super) writes: Vec<String>,
    pub(super) notices: Vec<(&'static str, &'static str)>,
}

impl Lab {
    pub(super) fn new(cols: u32, rows: u32) -> Self {
        let mut runner = RunnerLogic::new().expect("logic");
        runner.init(b"").expect("init");
        runner.set_shell(1, 1);
        let resize = crate::TermResizeRequest::new(cols, rows).encode();
        runner.intent("resize", &resize).expect("resize");
        let mut lab = Self {
            runner,
            viewer: ViewerLogic::new(),
            query: None,
            writes: Vec::new(),
            notices: Vec::new(),
        };
        lab.load();
        lab
    }

    /// Lines `0..count` named `l<n>`, leaving the cursor after the last one.
    pub(super) fn numbered(cols: u32, rows: u32, count: u32) -> Self {
        let mut lab = Self::new(cols, rows);
        let lines: Vec<String> = (0..count).map(|line| format!("l{line}")).collect();
        lab.out(&lines.join("\r\n"));
        lab
    }

    pub(super) fn absorb(&mut self, outputs: Outputs) -> Vec<ViewerAction> {
        if let Some(query) = outputs.query {
            assert!(self.query.is_none(), "TV-15: one pending query");
            self.query = Some(query);
        }
        self.writes.extend(outputs.clipboard);
        self.notices.extend(outputs.notice);
        outputs.actions
    }

    pub(super) fn load(&mut self) {
        let outputs = self.viewer.load(&self.runner.state_bytes()).expect("load");
        assert!(outputs.clipboard.is_none() && outputs.actions.is_empty());
        self.absorb(outputs);
    }

    pub(super) fn out(&mut self, bytes: &str) {
        self.runner.output(1, 1, bytes.as_bytes()).expect("output");
        self.load();
    }

    /// Delivers query results until the viewer asks nothing more.
    pub(super) fn answer(&mut self) -> usize {
        let mut answered = 0;
        while let Some(query) = self.query.take() {
            let response = self.runner.query(query.method(), query.payload());
            let response = response.expect("known query");
            let outputs = self.viewer.query_result(query.method(), Some(&response));
            self.absorb(outputs);
            answered += 1;
            assert!(answered < 1000, "queries never settle");
        }
        answered
    }

    pub(super) fn send(&mut self, event: InputEvent) -> Vec<ViewerAction> {
        let outputs = self.viewer.handle(&InputEventRecord {
            key: KEY_TERMINAL.to_owned(),
            event,
        });
        self.absorb(outputs)
    }

    pub(super) fn key(&mut self, name: KeyName, mods: [bool; 4]) -> Vec<ViewerAction> {
        let [shift, ctrl, alt, meta] = mods;
        self.send(InputEvent::Key {
            name,
            shift,
            ctrl,
            alt,
            meta,
        })
    }

    pub(super) fn copy(&mut self) -> Vec<ViewerAction> {
        self.key(KeyName::Character("c".to_owned()), META)
    }

    pub(super) fn mouse(
        &mut self,
        action: MouseAction,
        button: MouseButton,
        (col, row): (u32, u32),
        shift: bool,
    ) -> Vec<ViewerAction> {
        self.send(InputEvent::Mouse {
            action,
            button,
            col,
            row,
            shift,
            ctrl: false,
            alt: false,
            meta: false,
        })
    }

    pub(super) fn wheel(&mut self, button: MouseButton) -> Vec<ViewerAction> {
        self.mouse(MouseAction::Wheel, button, (0, 0), false)
    }

    /// Three wheel events: three rows, or three arrow keys.
    pub(super) fn wheel_3(&mut self, button: MouseButton) -> Vec<ViewerAction> {
        (0..3).flat_map(|_| self.wheel(button)).collect()
    }

    /// The host's events of a double or triple click, button still down.
    pub(super) fn multi(&mut self, count: u32, (col, row): (u32, u32)) {
        self.mouse(MouseAction::Press, MouseButton::Left, (col, row), false);
        self.send(InputEvent::MultiPress { count, col, row });
    }

    pub(super) fn release(&mut self, at: (u32, u32)) {
        self.mouse(MouseAction::Release, MouseButton::Left, at, false);
    }

    pub(super) fn drag(&mut self, from: (u32, u32), to: (u32, u32)) {
        let left = MouseButton::Left;
        self.mouse(MouseAction::Press, left, from, false);
        self.mouse(MouseAction::Motion, left, to, false);
        self.mouse(MouseAction::Release, left, to, false);
    }

    pub(super) fn view(&self) -> View {
        let tree = self.viewer.tree();
        let node = tree.nodes.first().expect("terminal node");
        let Widget::TerminalView {
            lines,
            cursor,
            scrolled_rows,
            new_rows,
            selection,
            font_size,
            ..
        } = &node.widget
        else {
            panic!("terminal view expected");
        };
        lattice_view_tree::validate_tree(&tree).expect("tree validates");
        View {
            lines: lines
                .iter()
                .map(|line| line.runs.iter().map(|run| run.text.as_str()).collect())
                .collect(),
            scrolled_rows: *scrolled_rows,
            new_rows: *new_rows,
            selection: *selection,
            cursor_visible: cursor.visible,
            font_size: *font_size,
        }
    }
}
