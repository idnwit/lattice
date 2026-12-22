//! The committed viewer stays inside the call limits on a very long logical
//! line (TV-58).

#![expect(
    clippy::expect_used,
    reason = "integration tests drive fixed valid fixtures with expect"
)]

use std::sync::Arc;

use lattice_deck_bridge::{DeckViewerHost, UnavailableEffects};
use lattice_input_events::{
    InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton, encode_event,
};
use lattice_terminal_common::{KEY_TERMINAL, RunnerLogic, TermResizeRequest};
use lattice_terminal_package::VIEWER_COMPONENT;
use lattice_wasm_engine::{
    EngineLimits, ViewerGrants, ViewerInstanceV1_1, WasmEngine, WasmEngineError,
};

const COLS: u32 = 200;
const ROWS: u32 = 50;

struct Lab {
    runner: RunnerLogic,
    viewer: ViewerInstanceV1_1,
}

impl Lab {
    /// A viewer over `rows` rows of one unbroken logical line.
    fn new(rows: u32) -> Self {
        let mut runner = RunnerLogic::new().expect("logic");
        runner.init(b"").expect("init");
        runner.set_shell(1, 1);
        let resize = TermResizeRequest::new(COLS, ROWS).encode();
        runner.intent("resize", &resize).expect("resize");
        let line = "a".repeat((COLS * rows) as usize);
        for chunk in line.as_bytes().chunks(16_384) {
            runner.output(1, 1, chunk).expect("output");
        }
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        // An empty canonical `SettingsSnapshot`; no effect runs here.
        let host = DeckViewerHost::try_new(vec![0], Arc::new(UnavailableEffects)).expect("host");
        let mut viewer = engine
            .compile_viewer_v1_1(
                VIEWER_COMPONENT,
                ViewerGrants::from_manifest(1, 1, 1, 2, true),
            )
            .expect("compiles")
            .instantiate(host)
            .expect("instantiates");
        viewer.load(&runner.state_bytes()).expect("load");
        Self { runner, viewer }
    }

    fn answer(&mut self) {
        while let Some((method, payload)) = self.viewer.pending_query() {
            let (method, payload) = (method.to_owned(), payload.to_vec());
            let response = self.runner.query(&method, &payload).expect("query");
            self.viewer
                .query_result(&method, Some(&response))
                .expect("query result");
        }
    }

    fn send(&mut self, event: InputEvent) -> Result<(), WasmEngineError> {
        let record = InputEventRecord {
            key: KEY_TERMINAL.to_owned(),
            event,
        };
        self.viewer.handle(&encode_event(&record)).map(|_| ())
    }

    fn mouse(&mut self, action: MouseAction, col: u32, row: u32) -> Result<(), WasmEngineError> {
        self.send(InputEvent::Mouse {
            action,
            button: MouseButton::Left,
            col,
            row,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        })
    }

    /// Pages from the oldest row back to live so that history is cached.
    fn cache_history(&mut self, rows: u32) {
        let key = |name| InputEvent::Key {
            name,
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        };
        self.send(key(KeyName::Home)).expect("home");
        self.answer();
        for _ in 0..rows / (ROWS - 1) + 1 {
            self.send(key(KeyName::PageDown)).expect("page down");
            self.answer();
        }
    }
}

#[test]
fn tv_58_clicks_on_a_very_long_line_stay_inside_the_call_limits() {
    let rows = 2_100;
    let mut lab = Lab::new(rows);
    lab.cache_history(rows);
    for count in [2, 3] {
        lab.mouse(MouseAction::Press, 5, 5).expect("press");
        let clicked = lab.send(InputEvent::MultiPress {
            count,
            col: 5,
            row: 5,
        });
        assert_eq!(clicked, Ok(()), "count={count}");
        assert_eq!(
            lab.mouse(MouseAction::Motion, 9, 9),
            Ok(()),
            "count={count}"
        );
        assert_eq!(
            lab.mouse(MouseAction::Release, 9, 9),
            Ok(()),
            "count={count}"
        );
    }
}
