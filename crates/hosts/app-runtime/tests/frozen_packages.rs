//! The committed frozen 1.0 demo and sample components stay v0-valid under
//! the current view-tree and input-event contracts.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests fail loudly when committed frozen components drift"
)]

use std::collections::BTreeMap;

use lattice_demo_common::{DemoState, KEY_INCREMENT, decode_demo_state, encode_demo_state};
use lattice_demo_package::{RUNNER_COMPONENT as DEMO_RUNNER, VIEWER_COMPONENT as DEMO_VIEWER};
use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sample_package::{
    KEY_BUMP, RUNNER_COMPONENT as SAMPLE_RUNNER, VIEWER_COMPONENT as SAMPLE_VIEWER,
};
use lattice_sync_state::{Node, Registry, decode_node, encode_node};
use lattice_view_tree::{TreeDecode, decode_tree};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::RenderEnv;

fn render_env() -> RenderEnv {
    RenderEnv {
        instance: "0123456789abcdef0123456789abcdef".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    }
}

fn assert_v0_tree(bytes: &[u8]) -> lattice_view_tree::ViewTree {
    match decode_tree(bytes) {
        TreeDecode::Accepted(tree) => {
            assert_eq!(tree.vocabulary_version, 0, "frozen component renders v0");
            tree
        }
        other => panic!("frozen component tree must be accepted v0: {other:?}"),
    }
}

fn run_demo_runner(engine: &WasmEngine) {
    let mut runner = engine
        .compile_runner(DEMO_RUNNER)
        .expect("frozen demo runner compiles")
        .instantiate()
        .expect("frozen demo runner instantiates");
    runner.init(&[]).expect("frozen demo runner init");
    let state = runner.state().expect("frozen demo runner state");
    decode_demo_state(&state).expect("frozen demo runner state is valid");
    runner
        .start_transaction_succeeded()
        .expect("frozen demo runner start transaction");
}

#[test]
fn frozen_demo_components_are_v0_valid_under_current_contracts() {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    run_demo_runner(&engine);
    let mut viewer = engine
        .compile_viewer(DEMO_VIEWER)
        .expect("frozen demo viewer compiles")
        .instantiate()
        .expect("frozen demo viewer instantiates");
    viewer
        .load(&encode_demo_state(&DemoState::initial()))
        .expect("frozen demo viewer load");
    let tree_bytes = viewer
        .render(&render_env())
        .expect("frozen demo viewer render");
    assert_v0_tree(&tree_bytes);
    let event = encode_event(&InputEventRecord {
        key: KEY_INCREMENT.to_owned(),
        event: InputEvent::Press,
    });
    let actions = viewer
        .handle(&event)
        .expect("frozen demo viewer handle v0 press");
    assert_eq!(
        actions.first().map(|action| action.method.as_str()),
        Some("increment")
    );
}

fn sample_state_bytes() -> Vec<u8> {
    let mut entries = BTreeMap::new();
    entries.insert("count".to_owned(), Node::number(0.0).expect("zero"));
    entries.insert("armed".to_owned(), Node::string(""));
    encode_node(&Node::Map(entries))
}

fn run_sample_runner(engine: &WasmEngine) {
    let mut runner = engine
        .compile_runner(SAMPLE_RUNNER)
        .expect("frozen sample runner compiles")
        .instantiate()
        .expect("frozen sample runner instantiates");
    runner.init(&[]).expect("frozen sample runner init");
    let state = runner.state().expect("frozen sample runner state");
    decode_node(&state, &Registry::new()).expect("frozen sample runner state is valid");
    runner
        .start_transaction_succeeded()
        .expect("frozen sample runner start transaction");
}

#[test]
fn frozen_sample_components_are_v0_valid_under_current_contracts() {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    run_sample_runner(&engine);
    let mut viewer = engine
        .compile_viewer(SAMPLE_VIEWER)
        .expect("frozen sample viewer compiles")
        .instantiate()
        .expect("frozen sample viewer instantiates");
    viewer
        .load(&sample_state_bytes())
        .expect("frozen sample viewer load");
    let tree_bytes = viewer
        .render(&render_env())
        .expect("frozen sample viewer render");
    assert_v0_tree(&tree_bytes);
    let event = encode_event(&InputEventRecord {
        key: KEY_BUMP.to_owned(),
        event: InputEvent::Press,
    });
    let actions = viewer
        .handle(&event)
        .expect("frozen sample viewer handle v0 press");
    assert_eq!(
        actions.first().map(|action| action.method.as_str()),
        Some("bump")
    );
}
