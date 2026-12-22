use std::fmt;

use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_state::{Node, encode_node};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};

use crate::abi::{runner, viewer};
use crate::cell::{STATE_BUSY, with_state};
use crate::runner::RunnerExport;
use crate::runner_v1_1::RunnerExportV1_1;
use crate::viewer::ViewerExport;
use crate::viewer_v1_1::ViewerExportV1_1;
use crate::{Action, INVALID_INPUT_EVENT, RenderEnv, Runner, Viewer};

#[derive(Debug, PartialEq, Eq)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refused")
    }
}

/// Runner keeping a counter in a one-field string node.
#[derive(Default)]
struct Counter {
    count: u32,
}

impl Runner for Counter {
    type Error = Refused;

    fn init(&mut self, params: &[u8]) -> Result<(), Refused> {
        if params.is_empty() {
            Ok(())
        } else {
            Err(Refused)
        }
    }

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        let text = std::str::from_utf8(state).map_err(|_| Refused)?;
        self.count = text.parse().map_err(|_| Refused)?;
        Ok(())
    }

    fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), Refused> {
        match method {
            "bump" => {
                self.count += 1;
                Ok(())
            }
            _ => Err(Refused),
        }
    }

    fn state(&self) -> Node {
        Node::string(&self.count.to_string())
    }
}

type CounterExport = RunnerExport<Counter>;

fn env(instance: &str) -> viewer::RenderEnv {
    viewer::RenderEnv {
        instance: instance.to_owned(),
        project: Some("p1".to_owned()),
        focused_instance: None,
        focused_project: None,
    }
}

/// Viewer rendering its loaded text and the rendered instance id.
#[derive(Default)]
struct Echo {
    text: String,
}

impl Echo {
    fn tree(text: &str, instance: &str) -> ViewTree {
        ViewTree {
            vocabulary_version: 0,
            nodes: vec![ViewNode {
                key: "root".to_owned(),
                parent: None,
                widget: Widget::Text {
                    text: format!("{text}@{instance}"),
                    tone: Tone::Default,
                },
            }],
        }
    }
}

impl Viewer for Echo {
    type Error = Refused;

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        self.text = String::from_utf8(state.to_vec()).map_err(|_| Refused)?;
        Ok(())
    }

    fn render(&self, env: &RenderEnv) -> ViewTree {
        Self::tree(&self.text, env.instance())
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, Refused> {
        match &event.event {
            InputEvent::Press => Ok(vec![
                Action::new("first", event.key.clone().into_bytes()),
                Action::new("second", Vec::new()),
            ]),
            _ => Err(Refused),
        }
    }
}

type EchoExport = ViewerExport<Echo>;

fn press(key: &str) -> Vec<u8> {
    encode_event(&InputEventRecord {
        key: key.to_owned(),
        event: InputEvent::Press,
    })
}

#[test]
fn state_cell_starts_at_default_and_keeps_writes() {
    #[derive(Default)]
    struct Slot(u8);
    assert_eq!(with_state(|slot: &mut Slot| slot.0), Ok(0));
    assert_eq!(with_state(|slot: &mut Slot| slot.0 = 7), Ok(()));
    assert_eq!(with_state(|slot: &mut Slot| slot.0), Ok(7));
}

#[test]
fn state_cell_resets_when_another_type_is_asked_for() {
    #[derive(Default)]
    struct First(u8);
    #[derive(Default)]
    struct Second(u8);
    assert_eq!(with_state(|first: &mut First| first.0 = 3), Ok(()));
    assert_eq!(with_state(|second: &mut Second| second.0), Ok(0));
    assert_eq!(with_state(|first: &mut First| first.0), Ok(0));
}

#[test]
fn state_cell_refuses_reentrant_access_wr_33() {
    #[derive(Default)]
    struct Slot;
    let nested = with_state(|_: &mut Slot| with_state(|_: &mut Slot| ()));
    assert_eq!(nested, Ok(Err(STATE_BUSY)));
}

#[test]
fn runner_glue_returns_app_error_text() {
    use runner::Guest;
    assert_eq!(CounterExport::init(vec![1]), Err("refused".to_owned()));
    assert_eq!(
        CounterExport::intent("nope".to_owned(), Vec::new()),
        Err("refused".to_owned())
    );
}

#[test]
fn runner_glue_encodes_state_node_canonically_wr_31() {
    use runner::Guest;
    assert_eq!(CounterExport::init(Vec::new()), Ok(()));
    assert_eq!(CounterExport::intent("bump".to_owned(), Vec::new()), Ok(()));
    assert_eq!(CounterExport::state(), encode_node(&Node::string("1")));
    assert_eq!(CounterExport::load(b"41".to_vec()), Ok(()));
    assert_eq!(CounterExport::intent("bump".to_owned(), Vec::new()), Ok(()));
    assert_eq!(CounterExport::state(), encode_node(&Node::string("42")));
}

#[test]
fn viewer_glue_renders_with_the_given_env() {
    use viewer::Guest;
    assert_eq!(EchoExport::load(b"hi".to_vec()), Ok(()));
    assert_eq!(
        EchoExport::render(env("i1")),
        encode_tree(&Echo::tree("hi", "i1"))
    );
    assert_eq!(EchoExport::load(vec![0xff]), Err("refused".to_owned()));
    assert_eq!(
        EchoExport::render(env("i2")),
        encode_tree(&Echo::tree("hi", "i2"))
    );
}

#[test]
fn viewer_glue_keeps_action_order_wr_46() {
    use viewer::Guest;
    let actions = EchoExport::handle(press("k")).expect("press is handled");
    let got: Vec<(String, Vec<u8>)> = actions
        .into_iter()
        .map(|action| (action.method, action.payload))
        .collect();
    let want = vec![
        ("first".to_owned(), b"k".to_vec()),
        ("second".to_owned(), Vec::new()),
    ];
    assert_eq!(got, want);
}

#[test]
fn viewer_glue_rejects_invalid_event_bytes_before_the_app() {
    use viewer::Guest;
    let cases: [(&str, Vec<u8>); 3] = [
        ("empty", Vec::new()),
        ("trailing", [press("k"), vec![0]].concat()),
        ("empty-key", press("")),
    ];
    for (name, bytes) in cases {
        let got = EchoExport::handle(bytes).map(|_| ());
        assert_eq!(got, Err(INVALID_INPUT_EVENT.to_owned()), "case={name}");
    }
}

#[test]
fn render_env_exposes_every_wit_field_wa_6() {
    let env = RenderEnv::from(viewer::RenderEnv {
        instance: "i".to_owned(),
        project: Some("p".to_owned()),
        focused_instance: Some("fi".to_owned()),
        focused_project: Some("fp".to_owned()),
    });
    let got = (
        env.instance(),
        env.project(),
        env.focused_instance(),
        env.focused_project(),
    );
    assert_eq!(got, ("i", Some("p"), Some("fi"), Some("fp")));
}

#[test]
fn action_keeps_its_segment_and_payload_wr_8() {
    let action = Action::new("set_note", vec![1, 2]);
    assert_eq!(
        (action.method(), action.payload()),
        ("set_note", &[1_u8, 2][..])
    );
}

/// 1.1 runner overriding the additive capability methods.
#[derive(Default)]
struct CapableRunner {
    count: u32,
    events: u32,
    delta: Vec<u8>,
}

impl Runner for CapableRunner {
    type Error = Refused;

    fn init(&mut self, params: &[u8]) -> Result<(), Refused> {
        if params.is_empty() {
            Ok(())
        } else {
            Err(Refused)
        }
    }

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        self.count = std::str::from_utf8(state)
            .map_err(|_| Refused)?
            .parse()
            .map_err(|_| Refused)?;
        Ok(())
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), Refused> {
        match method {
            "bump" => {
                self.count += 1;
                self.delta = payload.to_vec();
                Ok(())
            }
            _ => Err(Refused),
        }
    }

    fn state(&self) -> Node {
        Node::string(&self.count.to_string())
    }

    fn state_delta(&self) -> Vec<u8> {
        self.delta.clone()
    }

    fn process_event(&mut self, event: &crate::ProcEvent) -> Result<(), Refused> {
        if matches!(event, crate::ProcEvent::Gap) {
            self.events += 1;
            Ok(())
        } else {
            Err(Refused)
        }
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, Refused> {
        if method == "echo" {
            Ok(payload.to_vec())
        } else {
            Err(Refused)
        }
    }
}

type CapableRunnerExport = RunnerExportV1_1<CapableRunner>;

#[test]
fn runner_v1_1_glue_runs_new_exports() {
    use crate::abi::v1_1::runner_v1_1::Guest as GuestV1_1;
    assert_eq!(CapableRunnerExport::init(Vec::new()), Ok(()));
    assert_eq!(
        CapableRunnerExport::intent("bump".to_owned(), b"d".to_vec()),
        Ok(())
    );
    assert_eq!(
        CapableRunnerExport::state(),
        encode_node(&Node::string("1"))
    );
    assert_eq!(CapableRunnerExport::state_delta(), b"d");
    assert_eq!(
        CapableRunnerExport::process_event(crate::ProcEvent::Gap),
        Ok(())
    );
    assert_eq!(
        CapableRunnerExport::query("echo".to_owned(), b"q".to_vec()),
        Ok(b"q".to_vec())
    );
    assert_eq!(
        CapableRunnerExport::query("nope".to_owned(), Vec::new()),
        Err("refused".to_owned())
    );
    assert_eq!(
        CapableRunnerExport::process_event(crate::ProcEvent::Output(crate::ProcOutput {
            proc: crate::ProcRef { proc: 1, epoch: 1 },
            bytes: Vec::new(),
        })),
        Err("refused".to_owned())
    );
}

/// 1.1 viewer overriding the additive capability methods.
#[derive(Default)]
struct CapableViewer {
    state: Vec<u8>,
    snapshot_len: usize,
    query_response: Option<Vec<u8>>,
}

impl Viewer for CapableViewer {
    type Error = Refused;

    fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        self.state = state.to_vec();
        Ok(())
    }

    fn render(&self, env: &RenderEnv) -> ViewTree {
        Echo::tree(&String::from_utf8_lossy(&self.state), env.instance())
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, Refused> {
        Ok(vec![Action::new("echo", event.key.clone().into_bytes())])
    }

    fn settings_changed(&mut self) -> Result<(), Refused> {
        self.snapshot_len += 1;
        Ok(())
    }

    fn query_result(&mut self, method: &str, response: Option<&[u8]>) -> Result<(), Refused> {
        if method == "fail" {
            return Err(Refused);
        }
        self.query_response = response.map(<[u8]>::to_vec);
        Ok(())
    }
}

type CapableViewerExport = ViewerExportV1_1<CapableViewer>;

#[test]
fn viewer_v1_1_glue_runs_new_exports() {
    use crate::abi::v1_1::viewer_v1_1::Guest as ViewerGuestV1_1;
    assert_eq!(CapableViewerExport::load(b"hi".to_vec()), Ok(()));
    assert_eq!(CapableViewerExport::settings_changed(), Ok(()));
    assert_eq!(
        CapableViewerExport::query_result("q".to_owned(), Some(b"r".to_vec())),
        Ok(())
    );
    assert_eq!(
        CapableViewerExport::query_result("fail".to_owned(), None),
        Err("refused".to_owned())
    );
    let wit_env = crate::abi::v1_1::viewer_v1_1::RenderEnv {
        instance: "i1".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    };
    assert_eq!(
        CapableViewerExport::render(wit_env),
        encode_tree(&Echo::tree("hi", "i1"))
    );
    assert_eq!(
        CapableViewerExport::query_result("q".to_owned(), Some(b"r".to_vec())),
        Ok(())
    );
    assert_eq!(
        CapableViewerExport::handle(b"not-an-event".to_vec()).err(),
        Some(INVALID_INPUT_EVENT.to_owned())
    );
}

#[test]
fn process_capability_types_mirror_wit_order() {
    use crate::{ExitStatus, ProcEvent, ProcRef, ProcessError, Size};
    assert_eq!(ProcRef { proc: 2, epoch: 3 }, ProcRef { proc: 2, epoch: 3 });
    assert_eq!(Size { cols: 80, rows: 24 }, Size { cols: 80, rows: 24 });
    assert_eq!(ExitStatus::Signal(9), ExitStatus::Signal(9));
    assert_ne!(ProcessError::NoGrant, ProcessError::Closing);
    let event = ProcEvent::Output(crate::ProcOutput {
        proc: ProcRef { proc: 1, epoch: 1 },
        bytes: vec![1],
    });
    assert!(matches!(event, ProcEvent::Output(_)));
}

#[test]
fn capability_host_call_surface_is_exported() {
    let surface = [
        crate::process::spawn
            as fn(&str, crate::Size) -> Result<crate::ProcRef, crate::ProcessError>
            as usize,
        crate::process::write as fn(crate::ProcRef, &[u8]) -> Result<(), crate::ProcessError>
            as usize,
        crate::process::resize as fn(crate::ProcRef, crate::Size) -> Result<(), crate::ProcessError>
            as usize,
        crate::process::signal
            as fn(crate::ProcRef, crate::Signal) -> Result<(), crate::ProcessError>
            as usize,
        crate::process::finish as fn() -> Result<(), crate::ProcessError> as usize,
        crate::viewer_host::settings_snapshot as fn() -> Vec<u8> as usize,
        crate::viewer_host::effect as fn(&str, &[u8]) -> Result<(), String> as usize,
        crate::viewer_host::write_clipboard as fn(&str) -> Result<(), String> as usize,
        crate::viewer_host::notify as fn(&str, &str) -> Result<(), String> as usize,
        crate::viewer_host::open as fn(&str) -> Result<(), String> as usize,
        crate::viewer_host::query as fn(&str, &[u8]) -> Result<(), String> as usize,
        crate::viewer_host::queue_query as fn(&str, &[u8]) -> Result<(), String> as usize,
    ];
    assert!(surface.iter().all(|addr| *addr != 0));
    let event: Option<crate::ProcessEvent> = Some(crate::ProcEvent::Gap);
    assert!(matches!(event, Some(crate::ProcEvent::Gap)));
}

#[cfg(feature = "v1_2")]
#[test]
fn fs_host_call_surface_is_exported() {
    let surface = [
        crate::fs_host::read_dir as fn(&str) -> Result<crate::DirListing, crate::FsError> as usize,
        crate::fs_host::stat as fn(&str) -> Result<crate::Entry, crate::FsError> as usize,
        crate::fs_host::read_text as fn(&str) -> Result<String, crate::FsError> as usize,
    ];
    assert!(surface.iter().all(|addr| *addr != 0));
}

#[test]
fn guest_v1_1_wit_copy_differs_only_in_world_names() {
    let exact = include_str!("../../wasm-runtime/wit/1.1.0/app.wit");
    let guest = include_str!("../../wasm-runtime/wit/1.1.0-guest/app.wit");
    let renamed = exact
        .replace("world viewer {", "world viewer-guest {")
        .replace("world runner {", "world runner-guest {");
    assert_eq!(guest, renamed, "case=guest-wit-parity");
}

#[cfg(feature = "v1_2")]
type V1_2RunnerExport = crate::runner_v1_2::RunnerExportV1_2<CapableRunner>;
#[cfg(feature = "v1_2")]
type V1_2ViewerExport = crate::viewer_v1_2::ViewerExportV1_2<CapableViewer>;

#[cfg(feature = "v1_2")]
#[test]
fn runner_v1_2_glue_runs_exports_and_converts_process_events() {
    use crate::abi::v1_2::runner_v1_2::Guest as GuestV1_2;
    assert_eq!(V1_2RunnerExport::init(Vec::new()), Ok(()));
    assert_eq!(
        V1_2RunnerExport::intent("bump".to_owned(), b"d".to_vec()),
        Ok(())
    );
    assert_eq!(V1_2RunnerExport::state(), encode_node(&Node::string("1")));
    assert_eq!(V1_2RunnerExport::state_delta(), b"d");
    assert_eq!(
        V1_2RunnerExport::process_event(crate::abi::v1_2::runner_v1_2::ProcEvent::Gap),
        Ok(())
    );
    assert_eq!(
        V1_2RunnerExport::query("echo".to_owned(), b"q".to_vec()),
        Ok(b"q".to_vec())
    );
}

#[cfg(feature = "v1_2")]
#[test]
fn viewer_v1_2_glue_runs_exports_with_unchanged_world() {
    use crate::abi::v1_2::viewer_v1_2::Guest as ViewerGuestV1_2;
    assert_eq!(V1_2ViewerExport::load(b"hi".to_vec()), Ok(()));
    assert_eq!(V1_2ViewerExport::settings_changed(), Ok(()));
    assert_eq!(
        V1_2ViewerExport::query_result("q".to_owned(), Some(b"r".to_vec())),
        Ok(())
    );
    let wit_env = crate::abi::v1_2::viewer_v1_2::RenderEnv {
        instance: "i1".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    };
    assert_eq!(
        V1_2ViewerExport::render(wit_env),
        encode_tree(&Echo::tree("hi", "i1"))
    );
}

#[cfg(feature = "v1_2")]
#[test]
fn fs_capability_types_mirror_wit_order() {
    use crate::{DirListing, Entry, EntryKind, FsError};
    let entry = Entry {
        name: "a".to_owned(),
        kind: EntryKind::File,
        size: 3,
        mtime: -1,
        etag: Some("e".to_owned()),
    };
    assert_eq!(entry, entry.clone());
    assert_ne!(EntryKind::File, EntryKind::Dir);
    assert_eq!(EntryKind::Symlink, EntryKind::Symlink);
    let listing = DirListing {
        entries: vec![entry],
        truncated: true,
    };
    assert_eq!(listing.clone(), listing);
    assert_ne!(FsError::Denied, FsError::NotFound);
}

#[test]
fn guest_v1_2_wit_copy_differs_only_in_world_names() {
    let exact = include_str!("../../wasm-runtime/wit/1.2.0/app.wit");
    let guest = include_str!("../../wasm-runtime/wit/1.2.0-guest/app.wit");
    let renamed = exact
        .replace("world viewer {", "world viewer-guest-v12 {")
        .replace("world runner {", "world runner-guest-v12 {");
    assert_eq!(guest, renamed, "case=guest-wit-parity-1_2");
}

#[test]
fn guest_v1_3_wit_copy_differs_only_in_world_names() {
    let exact = include_str!("../../wasm-runtime/wit/1.3.0/app.wit");
    let guest = include_str!("../../wasm-runtime/wit/1.3.0-guest/app.wit");
    let renamed = exact
        .replace("world viewer {", "world viewer-guest-v13 {")
        .replace("world runner {", "world runner-guest-v13 {");
    assert_eq!(guest, renamed, "case=guest-wit-parity-1_3");
}

#[cfg(feature = "async")]
#[derive(Default)]
struct AsyncCounter {
    count: u32,
}

#[cfg(feature = "async")]
impl crate::AsyncRunner for AsyncCounter {
    type Error = Refused;

    async fn init(&mut self, params: &[u8]) -> Result<(), Refused> {
        if params.is_empty() {
            Ok(())
        } else {
            Err(Refused)
        }
    }

    async fn load(&mut self, state: &[u8]) -> Result<(), Refused> {
        self.count = std::str::from_utf8(state)
            .ok()
            .and_then(|text| text.parse().ok())
            .ok_or(Refused)?;
        Ok(())
    }

    async fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), Refused> {
        if method == "bump" {
            self.count += 1;
            Ok(())
        } else {
            Err(Refused)
        }
    }

    async fn state(&self) -> Node {
        Node::string(&self.count.to_string())
    }

    async fn state_delta(&self) -> Vec<u8> {
        b"delta".to_vec()
    }

    async fn process_event(&mut self, _event: &crate::ProcEvent) -> Result<(), Refused> {
        Ok(())
    }

    async fn query(&mut self, _method: &str, payload: &[u8]) -> Result<Vec<u8>, Refused> {
        Ok(payload.to_vec())
    }
}

#[cfg(feature = "async")]
type V1_3RunnerExport = crate::__private::RunnerExportV1_3<AsyncCounter>;
#[cfg(feature = "async")]
type V1_3ViewerExport = crate::__private::ViewerExportV1_3<CapableViewer>;

#[cfg(feature = "async")]
fn poll_once<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll};
    let waker = futures::task::noop_waker();
    let mut context = Context::from_waker(&waker);
    let mut future = Box::pin(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

#[cfg(feature = "async")]
#[test]
fn runner_v1_3_async_glue_runs_exports() {
    use crate::abi::v1_3::runner_v1_3::Guest as GuestV1_3;
    assert_eq!(poll_once(V1_3RunnerExport::init(Vec::new())), Ok(()));
    assert_eq!(
        poll_once(V1_3RunnerExport::intent("bump".to_owned(), b"d".to_vec())),
        Ok(())
    );
    assert_eq!(
        poll_once(V1_3RunnerExport::state()),
        encode_node(&Node::string("1"))
    );
    assert_eq!(poll_once(V1_3RunnerExport::state_delta()), b"delta");
    assert_eq!(
        poll_once(V1_3RunnerExport::process_event(
            crate::abi::v1_3::runner_v1_3::ProcEvent::Gap
        )),
        Ok(())
    );
    assert_eq!(
        poll_once(V1_3RunnerExport::query("echo".to_owned(), b"q".to_vec())),
        Ok(b"q".to_vec())
    );
}

#[cfg(feature = "async")]
#[test]
fn viewer_v1_3_glue_runs_exports_with_unchanged_world() {
    use crate::abi::v1_3::viewer_v1_3::Guest as ViewerGuestV1_3;
    assert_eq!(V1_3ViewerExport::load(b"hi".to_vec()), Ok(()));
    assert_eq!(V1_3ViewerExport::settings_changed(), Ok(()));
    assert_eq!(
        V1_3ViewerExport::query_result("q".to_owned(), Some(b"r".to_vec())),
        Ok(())
    );
    let wit_env = crate::abi::v1_3::viewer_v1_3::RenderEnv {
        instance: "i1".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    };
    assert_eq!(
        V1_3ViewerExport::render(wit_env),
        encode_tree(&Echo::tree("hi", "i1"))
    );
}

#[cfg(feature = "async")]
#[test]
fn async_capability_surface_is_exported() {
    let _: Option<crate::fs::File> = None;
    let _: Option<crate::net::TcpStream> = None;
    let _: Option<crate::JoinHandle<u8>> = None;
    assert!(crate::spawn(async { 0_u8 }).is_err());
    let _ = crate::task::yield_now;
    let _ = crate::MAX_GUEST_SPAWNED_TASKS;
    let cancel: fn(&mut crate::JoinHandle<u8>) = crate::JoinHandle::<u8>::cancel;
    let _ = cancel;
    let _ = crate::SpawnError::NoActiveExport.code();
    let _ = crate::SpawnError::LimitReached.code();
    let _ = crate::fs::open;
    let _ = crate::fs::read_dir;
    let _ = crate::fs::stat;
    let _ = crate::fs::mkdir;
    let _ = crate::fs::rename;
    let _ = crate::fs::remove;
    let _ = crate::fs::write_file;
    let _ = crate::fs::read_text;
    let _ = crate::net::connect;
    assert_eq!(
        crate::fs::error_message(crate::fs::FsError::Denied),
        "denied"
    );
    assert_eq!(
        crate::net::error_message(crate::net::NetError::Closed),
        "closed"
    );
    let _ = crate::fs::OpenMode::Read;
    let _ = crate::fs::RemoveMode::Permanent;
    let _ = crate::fs::SeekWhence::Start;
    #[cfg(feature = "v1_4")]
    {
        let _ = crate::fs::statvfs;
        let _: Option<crate::fs::FsUsage> = None;
    }
}
