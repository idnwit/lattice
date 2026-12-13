//! Echo viewer fixture: a viewer-world guest whose tree spells the
//! `RenderEnv` it received on its main surface and in `tools` and
//! `statusbar` extension fragments.
//!
//! Committed state containing the bytes `bad-tools` makes the `tools`
//! fragment hold an `Input`, which EX-13 forbids in every fragment.

wit_bindgen::generate!({
    world: "viewer",
    path: "../../../../app-sdk/wasm-runtime/wit",
});

use std::sync::atomic::{AtomicBool, Ordering};

use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};

static BAD_TOOLS: AtomicBool = AtomicBool::new(false);

struct Component;

fn spell(env: &RenderEnv) -> String {
    let or_dash = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
    format!(
        "p={};fi={};fp={}",
        or_dash(&env.project),
        or_dash(&env.focused_instance),
        or_dash(&env.focused_project)
    )
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn text(text: &str) -> Widget {
    Widget::Text {
        text: text.to_owned(),
        tone: Tone::Default,
    }
}

impl Guest for Component {
    fn load(state: Vec<u8>) -> Result<(), String> {
        let bad = state.windows(9).any(|window| window == b"bad-tools");
        BAD_TOOLS.store(bad, Ordering::Relaxed);
        Ok(())
    }

    fn render(env: RenderEnv) -> Vec<u8> {
        let spelled = spell(&env);
        let column = Widget::Column {
            gap: 0,
            grow: false,
        };
        let tools_leaf = if BAD_TOOLS.load(Ordering::Relaxed) {
            Widget::Input {
                placeholder: spelled.clone(),
                enabled: true,
            }
        } else {
            text(&spelled)
        };
        let row = Widget::Row {
            gap: 0,
            grow: false,
        };
        encode_tree(&ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                node("root", None, column.clone()),
                node("env", Some("root"), text(&spelled)),
                node("@ext/tools", Some("root"), column),
                node("tools-env", Some("@ext/tools"), tools_leaf),
                node("@ext/statusbar", Some("root"), row),
                node("status-env", Some("@ext/statusbar"), text(&spelled)),
            ],
        })
    }

    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(Vec::new())
    }
}

export!(Component);
