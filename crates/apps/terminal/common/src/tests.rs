#![expect(
    clippy::too_many_lines,
    reason = "fixture-style terminal tests exercise full request flows"
)]

use lattice_input_events::{InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton};
use lattice_terminal_grid::{Color, Run, Size, Snapshot};
use lattice_view_tree::Widget;

use crate::query_wire::ScrollbackBeforeRequest;
use crate::rpc::{TermKeyRequest, TermMouseRequest, TermPasteRequest, TermResizeRequest};
use crate::runner::{RunnerEffect, RunnerLogic};
use crate::viewer::{KEY_TERMINAL, ViewerLogic};

fn state_from_emulator(logic: &RunnerLogic) -> Vec<u8> {
    logic.state_bytes()
}

#[test]
fn state_roundtrips_through_schema_registry() {
    let mut runner = RunnerLogic::new().expect("logic");
    let bytes = state_from_emulator(&runner);
    let state = crate::decode_terminal_state(&bytes).expect("valid state");
    assert_eq!(state.title(), "");
    assert_eq!(state.mouse_mode(), "none");
    assert_eq!(
        (state.epoch(), state.oldest_seq(), state.next_seq()),
        (0, 0, 0)
    );
    assert_eq!(state.snapshot().size().cols(), 80);
    assert_eq!(state.snapshot().size().rows(), 24);
    let node = lattice_sync_state::decode_node(&bytes, &crate::terminal_registry())
        .expect("registry accepts state");
    assert_eq!(lattice_sync_state::encode_node(&node), bytes);

    let effects = runner.init(b"").expect("init");
    assert_eq!(effects, vec![RunnerEffect::Spawn { cols: 80, rows: 24 }]);
}

#[test]
fn invalid_state_is_rejected() {
    let snapshot = Snapshot::try_new(
        Size::try_new(1, 1).expect("size"),
        vec![
            lattice_terminal_grid::Row::try_new(vec![
                Run::try_new("x", Color::Default, Color::Default, 0).expect("run"),
            ])
            .expect("row"),
        ],
        lattice_terminal_grid::Cursor::new(
            0,
            0,
            true,
            lattice_terminal_grid::CursorShape::Default,
            false,
        ),
    )
    .expect("snapshot");
    assert!(
        crate::TerminalState::try_new(
            snapshot.clone(),
            "bad\u{7}".to_owned(),
            "none".to_owned(),
            0,
            0,
            0
        )
        .is_err()
    );
    assert!(
        crate::TerminalState::try_new(
            snapshot.clone(),
            "ok".to_owned(),
            "bogus".to_owned(),
            0,
            0,
            0
        )
        .is_err()
    );
    assert!(
        crate::TerminalState::try_new(snapshot, "ok".to_owned(), "none".to_owned(), 1, 2, 1)
            .is_err()
    );
}

#[test]
fn rpc_payloads_roundtrip_canonically() {
    let key = TermKeyRequest::new(
        KeyName::F5,
        crate::KeyAction::Repeat,
        true,
        false,
        true,
        false,
    );
    let bytes = key.encode();
    assert_eq!(TermKeyRequest::decode(&bytes).expect("decode"), key);
    assert!(TermKeyRequest::decode(&[bytes.as_slice(), &[0]].concat()).is_err());

    let paste = TermPasteRequest::new("a\rb".to_owned());
    assert_eq!(
        TermPasteRequest::decode(&paste.encode()).expect("decode"),
        paste
    );
    let mouse = TermMouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        3,
        4,
        true,
        true,
        false,
        false,
    );
    assert_eq!(
        TermMouseRequest::decode(&mouse.encode()).expect("decode"),
        mouse
    );
    let resize = TermResizeRequest::new(100, 30);
    assert_eq!(
        TermResizeRequest::decode(&resize.encode()).expect("decode"),
        resize
    );
    let request = ScrollbackBeforeRequest::new(2, 10, 4);
    assert_eq!(
        ScrollbackBeforeRequest::decode(&request.encode()).expect("decode"),
        request
    );
}

#[test]
fn runner_output_actions_and_query() {
    let mut runner = RunnerLogic::default();
    let effects = runner.init(b"").expect("init");
    assert_eq!(effects, vec![RunnerEffect::Spawn { cols: 80, rows: 24 }]);
    runner.set_shell(1, 1);
    let effects = runner.output(1, 1, b"hello").expect("output");
    assert!(effects.is_empty());
    let state = crate::decode_terminal_state(&runner.state_bytes()).expect("state");
    let row = state.snapshot().rows()[0].runs()[0].text();
    assert_eq!(row, "hello");

    let key = TermKeyRequest::new(
        KeyName::Character("a".into()),
        crate::KeyAction::Press,
        false,
        false,
        false,
        false,
    );
    let effects = runner.intent("key", &key.encode()).expect("key");
    assert_eq!(effects, vec![RunnerEffect::Write(b"a".to_vec())]);
    let release = TermKeyRequest::new(
        KeyName::Character("a".into()),
        crate::KeyAction::Release,
        false,
        false,
        false,
        false,
    );
    assert!(
        runner
            .intent("key", &release.encode())
            .expect("release")
            .is_empty()
    );

    let paste = TermPasteRequest::new("hi\r\nthere\u{7}".to_owned());
    let effects = runner.intent("paste", &paste.encode()).expect("paste");
    assert_eq!(effects, vec![RunnerEffect::Write(b"hi\nthere".to_vec())]);

    let resize = TermResizeRequest::new(100, 30);
    let effects = runner.intent("resize", &resize.encode()).expect("resize");
    assert_eq!(
        effects,
        vec![RunnerEffect::Resize {
            cols: 100,
            rows: 30
        }]
    );
    assert_eq!(
        runner.intent("resize", &TermResizeRequest::new(0, 1).encode()),
        Err(crate::TermError::BadSize)
    );

    let mouse = TermMouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        1,
        1,
        false,
        false,
        false,
        false,
    );
    assert!(
        runner
            .intent("mouse", &mouse.encode())
            .expect("mouse")
            .is_empty()
    );

    let effects = runner.output(1, 1, b"\x1b[c").expect("output with DA");
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, RunnerEffect::Reply(_)))
    );

    let query = ScrollbackBeforeRequest::new(0, 0, 1).encode();
    let response = runner.query("scrollback_before", &query).expect("query");
    assert!(!response.is_empty());
    assert_eq!(
        runner.query("nope", &query),
        Err(crate::TermError::BadRequest)
    );

    let finish = runner.exit(1, 1);
    assert_eq!(finish, vec![RunnerEffect::Finish]);
    assert_eq!(
        runner.intent("key", &key.encode()),
        Err(crate::TermError::NoShell)
    );
}

#[test]
fn viewer_renders_terminal_v1_and_maps_input() {
    let mut runner = RunnerLogic::default();
    runner.init(b"").expect("init");
    runner.set_shell(1, 1);
    runner.output(1, 1, b"\x1b[?1000hhi").expect("output");
    let bytes = runner.state_bytes();

    let mut viewer = ViewerLogic::default();
    viewer.load(&bytes).expect("load");
    let tree = viewer.tree();
    assert_eq!(tree.vocabulary_version, 1);
    assert_eq!(tree.nodes.len(), 1);
    assert_eq!(tree.nodes[0].key, KEY_TERMINAL);
    match &tree.nodes[0].widget {
        Widget::TerminalView {
            cols,
            rows,
            lines,
            font_size,
            ..
        } => {
            assert_eq!(
                (*cols, *rows, *font_size),
                (80, 24, crate::DEFAULT_FONT_SIZE)
            );
            assert_eq!(lines.len(), 24);
            assert_eq!(lines[0].runs[0].text, "hi");
        }
        other => panic!("unexpected widget {other:?}"),
    }

    let key = InputEventRecord {
        key: KEY_TERMINAL.to_owned(),
        event: InputEvent::Key {
            name: KeyName::Enter,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
    };
    let actions = viewer.handle(&key).actions;
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method(), "key");
    assert_eq!(
        TermKeyRequest::decode(actions[0].payload())
            .expect("key")
            .name(),
        &KeyName::Enter
    );

    let paste = InputEventRecord {
        key: KEY_TERMINAL.to_owned(),
        event: InputEvent::Paste {
            text: "x".to_owned(),
        },
    };
    assert_eq!(viewer.handle(&paste).actions[0].method(), "paste");
    let mouse = InputEventRecord {
        key: KEY_TERMINAL.to_owned(),
        event: InputEvent::Mouse {
            action: MouseAction::Press,
            button: MouseButton::Left,
            col: 1,
            row: 2,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
    };
    assert_eq!(viewer.handle(&mouse).actions[0].method(), "mouse");
    let resize = InputEventRecord {
        key: KEY_TERMINAL.to_owned(),
        event: InputEvent::Resize {
            cols: 100,
            rows: 30,
        },
    };
    assert_eq!(viewer.handle(&resize).actions[0].method(), "resize");
    let ignored = InputEventRecord {
        key: "other".to_owned(),
        event: InputEvent::Press,
    };
    assert!(viewer.handle(&ignored).actions.is_empty());
    viewer.settings_changed(&[]);
}

#[test]
fn state_delta_roundtrips_screen_meta_and_resize() {
    let registry = crate::terminal_registry();
    let mut runner = RunnerLogic::new().expect("logic");
    runner.init(b"").expect("init");
    runner.set_shell(1, 1);
    assert!(runner.state_delta().is_empty());

    let mut committed =
        lattice_sync_state::decode_node(&runner.state_bytes(), &registry).expect("initial node");

    let apply_and_verify = |runner: &RunnerLogic, committed: &mut lattice_sync_state::Node| {
        let delta = runner.state_delta();
        assert!(!delta.is_empty(), "expected non-empty state_delta");
        let batch = lattice_sync_state::decode_batch(&delta, &registry).expect("valid batch");
        lattice_sync_state::apply_batch(committed, &batch, &registry).expect("apply batch");
        assert_eq!(
            lattice_sync_state::encode_node(committed),
            runner.state_bytes()
        );
    };

    // 1. Keystroke echo + title + mouse mode change
    runner
        .output(1, 1, b"\x1b]2;agent\x07\x1b[?1000hhello")
        .expect("output");
    apply_and_verify(&runner, &mut committed);

    // 2. Scrollback meta increment (25 lines pushes into scrollback)
    let mut scroll = Vec::new();
    for i in 0..25 {
        scroll.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    runner.output(1, 1, &scroll).expect("scroll");
    apply_and_verify(&runner, &mut committed);

    // 3. Resize
    let resize = TermResizeRequest::new(100, 30);
    runner
        .intent("resize", &resize.encode())
        .expect("resize intent");
    apply_and_verify(&runner, &mut committed);
}
