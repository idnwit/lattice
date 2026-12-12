use std::collections::BTreeMap;

use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_state::{
    Node, Number, ObjectNode, encode_node, validate_tree as validate_state_tree,
};
use lattice_view_tree::{TreeDecode, Widget, decode_tree, validate_tree};

use crate::runner::{RunnerLogic, encode_note_payload};
use crate::state::DEMO_TYPE_NAME;
use crate::viewer::{KEY_NOTE_INPUT, ViewerLogic};
use crate::{
    DEMO_MAX_NOTE_BYTES, DemoError, DemoState, KEY_DECREMENT, KEY_INCREMENT, KEY_NOTE, KEY_RESET,
    METHOD_DECREMENT, METHOD_INCREMENT, METHOD_RESET, METHOD_SET_NOTE, decode_demo_state,
    demo_registry,
};

fn object(fields: BTreeMap<String, Node>) -> Node {
    Node::Object(ObjectNode {
        type_name: DEMO_TYPE_NAME.to_owned(),
        fields,
    })
}

fn valid_node(count: f64, note: &str) -> Node {
    let mut fields = BTreeMap::new();
    fields.insert(
        "count".to_owned(),
        Node::Number(Number::try_new(count).expect("finite")),
    );
    fields.insert("note".to_owned(), Node::string(note));
    object(fields)
}

fn event(key: &str, event: InputEvent) -> Vec<u8> {
    encode_event(&InputEventRecord {
        key: key.to_owned(),
        event,
    })
}

#[test]
fn initial_state_encoding_is_exact_canonical_golden() {
    let runner = RunnerLogic::new();
    let want = vec![
        6, 10, 100, 101, 109, 111, 95, 115, 116, 97, 116, 101, 2, 5, 99, 111, 117, 110, 116, 2, 0,
        0, 0, 0, 0, 0, 0, 0, 4, 110, 111, 116, 101, 3, 0,
    ];
    assert_eq!(runner.state_bytes(), want, "case=initial-golden");
}

#[test]
fn demo_registry_validates_the_complete_demo_schema() {
    validate_state_tree(&valid_node(0.0, ""), &demo_registry()).expect("valid demo schema");
    let initial = DemoState::initial();
    assert_eq!(initial.count(), 0.0, "case=initial-count");
    assert_eq!(initial.note(), "", "case=initial-note");
}

#[test]
fn canonical_state_roundtrips_negative_count_and_note() {
    let bytes = encode_node(&valid_node(-42.0, "hello"));
    let state = decode_demo_state(&bytes).expect("valid demo state");
    assert_eq!(state.count(), -42.0, "case=count");
    assert_eq!(state.note(), "hello", "case=note");
    assert_eq!(
        crate::encode_demo_state(&state),
        bytes,
        "case=canonical-roundtrip"
    );
}

#[test]
fn state_schema_rejects_wrong_shape_and_values() {
    let mut missing = BTreeMap::new();
    missing.insert("count".to_owned(), Node::number(0.0).expect("valid"));
    let mut extra = match valid_node(0.0, "") {
        Node::Object(object) => object.fields,
        _ => panic!("test constructor makes an object"),
    };
    extra.insert("extra".to_owned(), Node::Null);
    let mut wrong_type = BTreeMap::new();
    wrong_type.insert("count".to_owned(), Node::string("0"));
    wrong_type.insert("note".to_owned(), Node::string(""));
    let cases = [
        ("missing-note", encode_node(&object(missing))),
        ("extra-field", encode_node(&object(extra))),
        ("wrong-count-type", encode_node(&object(wrong_type))),
        ("fractional-count", encode_node(&valid_node(1.5, ""))),
        (
            "infinite-count",
            encode_node(&valid_node(f64::INFINITY, "")),
        ),
        (
            "oversize-note",
            encode_node(&valid_node(0.0, &"n".repeat(DEMO_MAX_NOTE_BYTES + 1))),
        ),
        ("trailing-bytes", {
            let mut bytes = encode_node(&valid_node(0.0, ""));
            bytes.push(0);
            bytes
        }),
    ];
    for (name, bytes) in cases {
        assert_eq!(
            decode_demo_state(&bytes),
            Err(DemoError::InvalidState),
            "case={name}"
        );
    }
}

#[test]
fn runner_accepts_exactly_empty_init_params() {
    let mut runner = RunnerLogic::new();
    assert_eq!(runner.init(&[]), Ok(()), "case=empty");
    assert_eq!(
        runner.init(&[0]),
        Err(DemoError::NonEmptyInitParams),
        "case=nonempty"
    );
}

#[test]
fn runner_load_validates_before_replacing_state() {
    let mut runner = RunnerLogic::new();
    runner.intent(METHOD_INCREMENT, &[]).expect("valid intent");
    let before = runner.state_bytes();
    assert_eq!(
        runner.load(&[0xff]),
        Err(DemoError::InvalidState),
        "case=malformed-load"
    );
    assert_eq!(runner.state_bytes(), before, "case=no-mutation");
}

#[test]
fn valid_intents_mutate_in_order() {
    let mut runner = RunnerLogic::new();
    for (name, method, count) in [
        ("increment", METHOD_INCREMENT, 1.0),
        ("increment-again", METHOD_INCREMENT, 2.0),
        ("decrement", METHOD_DECREMENT, 1.0),
        ("reset", METHOD_RESET, 0.0),
    ] {
        runner.intent(method, &[]).expect("valid zero-byte intent");
        assert_eq!(runner.state().count(), count, "case={name}");
    }
    let payload = encode_note_payload("hello");
    runner
        .intent(METHOD_SET_NOTE, &payload)
        .expect("valid note intent");
    assert_eq!(runner.state().note(), "hello", "case=set-note");
}

#[test]
fn invalid_intents_do_not_mutate_state() {
    let mut runner = RunnerLogic::new();
    runner.intent(METHOD_INCREMENT, &[]).expect("valid intent");
    let payload = encode_note_payload("keep");
    runner
        .intent(METHOD_SET_NOTE, &payload)
        .expect("valid intent");
    let before = runner.state_bytes();
    let oversized = encode_note_payload(&"x".repeat(DEMO_MAX_NOTE_BYTES + 1));
    let noncanonical_len = vec![0x81, 0x00, b'x'];
    let mut trailing = encode_note_payload("bad");
    trailing.push(0);
    let cases: Vec<(&str, &str, Vec<u8>)> = vec![
        ("unknown-method", "unknown", Vec::new()),
        ("increment-nonempty", METHOD_INCREMENT, vec![0]),
        ("decrement-nonempty", METHOD_DECREMENT, vec![0]),
        ("reset-nonempty", METHOD_RESET, vec![0]),
        ("set-note-trailing", METHOD_SET_NOTE, trailing),
        (
            "set-note-noncanonical-len",
            METHOD_SET_NOTE,
            noncanonical_len,
        ),
        ("set-note-wrong-type", METHOD_SET_NOTE, vec![1]),
        ("set-note-oversize", METHOD_SET_NOTE, oversized),
    ];
    for (name, method, payload) in cases {
        assert!(
            runner.intent(method, &payload).is_err(),
            "case={name}:must-error"
        );
        assert_eq!(runner.state_bytes(), before, "case={name}:no-mutation");
    }
}

#[test]
fn exact_max_note_is_accepted() {
    let mut runner = RunnerLogic::new();
    let note = "x".repeat(DEMO_MAX_NOTE_BYTES);
    let payload = encode_note_payload(&note);
    runner
        .intent(METHOD_SET_NOTE, &payload)
        .expect("exact-bound note is valid");
    assert_eq!(runner.state().note().len(), DEMO_MAX_NOTE_BYTES);
}

#[test]
fn guest_error_strings_stay_within_abi_bound() {
    for error in [
        DemoError::NonEmptyInitParams,
        DemoError::InvalidState,
        DemoError::UnknownMethod,
        DemoError::InvalidPayload,
        DemoError::NoteTooLarge,
        DemoError::InvalidInputEvent,
    ] {
        assert!(
            error.to_string().len() <= lattice_wasm_runtime::MAX_ERROR_BYTES,
            "case={error}:error-bytes"
        );
    }
}

#[test]
fn viewer_render_is_valid_canonical_vocabulary_zero_tree() {
    let viewer = ViewerLogic::new();
    let bytes = viewer.render();
    let TreeDecode::Accepted(tree) = decode_tree(&bytes) else {
        panic!("demo tree must decode as accepted vocabulary zero");
    };
    assert_eq!(tree.vocabulary_version, 0, "case=vocabulary");
    validate_tree(&tree).expect("valid tree");
    assert_eq!(tree.nodes.len(), 8, "case=node-count");
    for key in [crate::KEY_ROOT, crate::KEY_COUNT, crate::KEY_CONTROLS] {
        assert!(
            tree.nodes.iter().any(|node| node.key == key),
            "case=stable-key-{key}"
        );
    }
    assert!(
        tree.nodes.iter().any(|node| {
            node.key == KEY_NOTE
                && matches!(&node.widget, Widget::Text { text, .. } if text == "Note: ")
        }),
        "case=shows-note"
    );
    for key in [KEY_INCREMENT, KEY_DECREMENT, KEY_RESET] {
        assert!(
            tree.nodes.iter().any(|node| {
                node.key == key && matches!(&node.widget, Widget::Button { enabled: true, .. })
            }),
            "case=button-{key}"
        );
    }
    assert!(
        tree.nodes.iter().any(|node| {
            node.key == KEY_NOTE_INPUT
                && matches!(&node.widget, Widget::Input { enabled: true, .. })
        }),
        "case=input"
    );
}

#[test]
fn viewer_presses_emit_empty_payload_actions_in_order() {
    let viewer = ViewerLogic::new();
    for (name, key, method) in [
        ("increment", KEY_INCREMENT, METHOD_INCREMENT),
        ("decrement", KEY_DECREMENT, METHOD_DECREMENT),
        ("reset", KEY_RESET, METHOD_RESET),
    ] {
        let actions = viewer
            .handle(&event(key, InputEvent::Press))
            .expect("valid input event");
        assert_eq!(actions.len(), 1, "case={name}:len");
        assert_eq!(actions[0].method(), method, "case={name}:method");
        assert_eq!(actions[0].payload(), &[], "case={name}:payload");
    }
}

#[test]
fn viewer_submit_emits_canonical_set_note_payload() {
    let viewer = ViewerLogic::new();
    let actions = viewer
        .handle(&event(
            KEY_NOTE_INPUT,
            InputEvent::Submit {
                text: "hello".to_owned(),
            },
        ))
        .expect("valid input event");
    assert_eq!(actions.len(), 1, "case=len");
    assert_eq!(actions[0].method(), METHOD_SET_NOTE, "case=method");
    assert_eq!(
        actions[0].payload(),
        &[5, 104, 101, 108, 108, 111],
        "case=canonical-payload"
    );
}

#[test]
fn viewer_ignores_irrelevant_valid_events() {
    let viewer = ViewerLogic::new();
    let cases = [
        ("wrong-key-press", event(KEY_NOTE_INPUT, InputEvent::Press)),
        (
            "wrong-key-submit",
            event(
                KEY_INCREMENT,
                InputEvent::Submit {
                    text: "ignored".to_owned(),
                },
            ),
        ),
        (
            "resize",
            event(KEY_NOTE_INPUT, InputEvent::Resize { cols: 80, rows: 24 }),
        ),
    ];
    for (name, bytes) in cases {
        assert_eq!(
            viewer.handle(&bytes),
            Ok(Vec::new()),
            "case={name}:empty-actions"
        );
    }
    assert_eq!(
        viewer.handle(&[0xff]),
        Err(DemoError::InvalidInputEvent),
        "case=malformed-input"
    );
}
