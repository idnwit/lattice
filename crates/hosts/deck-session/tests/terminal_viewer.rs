//! Real built-in terminal package through the deck session: package
//! embedding, manifest-derived 1.1.0 viewer grants, cached settings snapshot
//! delivery, and the v1 `Terminal` render tree.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{
    Deck, IID, Task, directory, engine_compile, engine_compile_with, iid, memory_pair, no_deadline,
    object, placement_content, poll_tasks, run_until, sources, workspace,
};
use lattice_app_package::{
    InstanceMode, Manifest, Package, Runner, SettingDecl, SettingScope, SettingType, SettingValue,
    SettingsSnapshot,
};
use lattice_deck_bridge::{EffectDispatcher, EffectOrigin, ViewerDriver, ViewerFactory};
use lattice_deck_model::{PlacementContent, ShellInput, ShellSurface, ViewerInput};
use lattice_deck_session::{AppSchema, CompileViewer, SendViewerFactory};
use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, RpcConn};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Node, decode_node};
use lattice_terminal_common::RunnerLogic;
use lattice_terminal_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, SCHEMA_VERSION, terminal_registry,
};
use lattice_view_tree::Widget;
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{Action, EffectCall, RenderEnv};
use lattice_workspace::{INSTANCES_STREAM, instance_state_stream_name, instances_registry_v1};
use tokio::sync::mpsc;

type Overrides = BTreeMap<String, SettingValue>;

fn overrides(values: &[(&str, i64)]) -> Overrides {
    let owned = |(name, value): &(&str, i64)| ((*name).to_owned(), SettingValue::Int(*value));
    values.iter().map(owned).collect()
}

fn terminal_record(package: &str) -> Node {
    object(
        "instance",
        &[
            ("app", Node::string(APP_ID)),
            ("package", Node::string(package)),
            ("mode", Node::string("pane")),
            ("phase", Node::string("running")),
            ("params", Node::string("")),
            ("extension_points", Node::List(Vec::new())),
        ],
    )
}

/// Records each effect with the viewer it came from.
struct Recorded(std::sync::mpsc::SyncSender<(Option<EffectOrigin>, EffectCall)>);

impl EffectDispatcher for Recorded {
    fn dispatch(&self, origin: Option<&EffectOrigin>, effect: EffectCall) -> Result<(), String> {
        self.0
            .try_send((origin.cloned(), effect))
            .expect("test receiver has room");
        Ok(())
    }
}

fn terminal_state_node(output: &[u8]) -> Node {
    let mut runner = RunnerLogic::new().expect("terminal runner logic");
    runner.set_shell(1, 1);
    runner.output(1, 1, output).expect("output feeds");
    let bytes = runner.state_bytes();
    decode_node(&bytes, &terminal_registry()).expect("terminal state node")
}

struct Worker {
    owner: Owner,
    router: OwnerRouter,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, package: &str, output: &[u8]) -> Self {
        let mut owner = Owner::new();
        owner
            .register_stream(StreamSpec::memory(
                INSTANCES_STREAM,
                1,
                1,
                directory(&[(IID, terminal_record(package))]),
                instances_registry_v1(),
            ))
            .expect("directory stream");
        owner
            .register_stream(StreamSpec::memory(
                instance_state_stream_name(&iid()),
                1,
                1,
                terminal_state_node(output),
                terminal_registry(),
            ))
            .expect("terminal state stream");
        let (incoming_tx, incoming) = mpsc::channel(16);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            owner,
            router: OwnerRouter::new(),
            incoming,
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(_) => {
                    // No viewer action is sent in this test.
                }
                Incoming::Channel(channel) => {
                    let driver = self
                        .router
                        .accept_channel(&mut self.owner, channel)
                        .expect("sync channel");
                    self.tasks.push(Box::pin(async move {
                        drop(driver.serve().await);
                    }));
                }
            }
        }
        self.router.pump(&mut self.owner).expect("owner pump");
    }
}

struct World {
    deck: Deck,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new() -> Self {
        Self::compiling(engine_compile())
    }

    fn compiling(compile: CompileViewer) -> Self {
        let package = Package::decode(PACKAGE_BYTES).expect("committed terminal package");
        assert_eq!(package.id().to_string(), CANONICAL_PACKAGE_ID.trim());
        Self::showing(compile, package, b"hello world", BTreeMap::new())
    }

    /// A deck with `overrides` over a worker that runs `package`.
    fn showing(
        compile: CompileViewer,
        package: Package,
        output: &[u8],
        overrides: Overrides,
    ) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let id = package.id().to_string();
        let mut viewers = sources(compile, no_deadline(), &[package]);
        viewers.register_schema(
            APP_ID,
            AppSchema {
                schema_version: SCHEMA_VERSION,
                registry: terminal_registry,
            },
        );
        viewers.set_overrides(APP_ID, overrides);
        Self {
            deck: Deck::manual_with_workspace(deck_rpc, viewers, &workspace()),
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, &id, output),
        }
    }

    fn step(&mut self) {
        self.worker.step();
        for task in self.deck.take_tasks() {
            self.deck_tasks.push(task);
        }
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
    }

    fn until(&mut self, case: &str, mut done: impl FnMut(&Self) -> bool) {
        run_until(case, || {
            self.step();
            done(self)
        });
    }
}

#[test]
fn terminal_package_compiles_delivers_settings_and_renders_v1_terminal() {
    let mut world = World::new();
    world.until("terminal-rendered", |world| {
        matches!(
            placement_content(&world.deck),
            PlacementContent::Ready { .. }
        )
    });
    let PlacementContent::Ready { app, nodes } = placement_content(&world.deck) else {
        panic!("case=ready");
    };
    assert_eq!(app, APP_ID, "case=app");
    let terminal = nodes
        .iter()
        .find(|node| node.key == "terminal")
        .expect("terminal root node");
    let Widget::TerminalView {
        cols,
        rows,
        lines,
        cursor,
        font_size,
        scrolled_rows,
        new_rows,
        selection,
    } = &terminal.widget
    else {
        panic!("case=terminal-widget got {:?}", terminal.widget);
    };
    assert_eq!((*cols, *rows), (80, 24), "case=grid-size");
    assert_eq!(*font_size, 13, "case=settings-default-font-size");
    assert_eq!((*scrolled_rows, *new_rows), (0, 0), "case=live");
    assert_eq!(*selection, None, "case=no-selection");
    assert_eq!(lines.len(), 24, "case=line-count");
    assert!(cursor.row < 24 && cursor.col < 80, "case=cursor-bounds");
}

#[test]
fn terminal_viewer_compile_denies_undeclared_settings_and_allows_declared() {
    let package = Package::decode(PACKAGE_BYTES).expect("committed terminal package");
    let compile = engine_compile();
    let without_settings = Manifest::try_new_with_capabilities(
        APP_ID.to_owned(),
        "0.1.0",
        "lattice:app@1.1.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec!["scrollback_before".to_owned()],
    )
    .expect("1.1 manifest without settings");
    assert!(
        compile(package.viewer(), &without_settings, true).is_none(),
        "case=undeclared-settings-denied"
    );
    assert!(
        compile(package.viewer(), package.manifest(), false).is_none(),
        "case=untrusted-denied"
    );
    let declared_without_spawn = Manifest::try_new_with_capabilities(
        APP_ID.to_owned(),
        "0.1.0",
        "lattice:app@1.1.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
        Vec::new(),
        vec![
            SettingDecl::try_new(
                "font_size".to_owned(),
                SettingType::Int,
                SettingValue::Int(13),
                SettingScope::User,
                "Font size".to_owned(),
                "Terminal font size".to_owned(),
                Some(8),
                Some(32),
                Vec::new(),
                None,
                false,
            )
            .expect("valid setting"),
        ],
        package.manifest().queries().to_vec(),
    )
    .expect("1.1 manifest with settings and queries");
    assert!(
        compile(package.viewer(), &declared_without_spawn, true).is_some(),
        "case=declared-settings-and-queries-allowed"
    );
}

fn input_of(event: InputEvent) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        iid(),
        ShellSurface::Main,
        "terminal".to_owned(),
        event,
    ))
}

fn mouse(action: MouseAction, col: u32) -> ShellInput {
    input_of(InputEvent::Mouse {
        action,
        button: MouseButton::Left,
        col,
        row: 0,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    })
}

// SC-14, TV-28, EF-30: the copy key event makes the real viewer write its
// selection, and the effect names the worker and instance it came from.
#[test]
fn the_copy_key_writes_the_selection_with_its_origin() {
    let (sender, effects) = std::sync::mpsc::sync_channel(4);
    let mut world = World::compiling(engine_compile_with(Arc::new(Recorded(sender))));
    world.until("terminal-rendered", |world| {
        matches!(
            placement_content(&world.deck),
            PlacementContent::Ready { .. }
        )
    });
    for input in [
        mouse(MouseAction::Press, 0),
        mouse(MouseAction::Motion, 4),
        mouse(MouseAction::Release, 4),
        input_of(InputEvent::Key {
            name: KeyName::Character("c".to_owned()),
            shift: false,
            ctrl: false,
            alt: false,
            meta: true,
        }),
    ] {
        world.deck.input(input).expect("viewer takes input");
        world.step();
    }
    let (origin, effect) = effects.try_recv().expect("case=copy-effect");
    assert_eq!(
        effect,
        EffectCall::WriteClipboard("hello".to_owned()),
        "case=text"
    );
    let origin = origin.expect("case=origin");
    assert_eq!(origin.worker(), Deck::worker().as_str(), "case=worker");
    assert_eq!(origin.instance(), &iid(), "case=instance");
}

/// What a viewer was told about its settings.
#[derive(Debug, PartialEq, Eq)]
enum Told {
    Created,
    /// `settings-changed`, with the snapshot it read when one was replaced.
    Changed(Option<Vec<u8>>),
}

/// Real viewers that also report their settings calls.
struct Watched {
    factory: SendViewerFactory,
    told: std::sync::mpsc::SyncSender<Told>,
}

struct WatchedViewer {
    viewer: Box<dyn ViewerDriver>,
    replaced: Option<Vec<u8>>,
    told: std::sync::mpsc::SyncSender<Told>,
}

impl ViewerFactory for Watched {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        self.told.try_send(Told::Created).expect("log has room");
        Ok(Box::new(WatchedViewer {
            viewer: self.factory.instantiate_viewer()?,
            replaced: None,
            told: self.told.clone(),
        }))
    }
}

impl ViewerDriver for WatchedViewer {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.viewer.load(state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        self.viewer.render(env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        self.viewer.handle(event)
    }

    fn is_dead(&self) -> bool {
        self.viewer.is_dead()
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        let told = Told::Changed(self.replaced.clone());
        self.told.try_send(told).expect("log has room");
        self.viewer.settings_changed()
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        self.replaced = Some(snapshot.clone());
        self.viewer.replace_settings_snapshot(snapshot)
    }
}

fn watched_compile() -> (CompileViewer, std::sync::mpsc::Receiver<Told>) {
    let (told, log) = std::sync::mpsc::sync_channel(64);
    let compile = engine_compile();
    let watched: CompileViewer = Arc::new(move |module, manifest, trusted| {
        let factory = compile(module, manifest, trusted)?;
        let told = told.clone();
        Some(Arc::new(Watched { factory, told }) as SendViewerFactory)
    });
    (watched, log)
}

/// Font size and scrolled rows of the shown terminal.
fn shown(world: &World) -> Option<(u32, u32)> {
    let PlacementContent::Ready { nodes, .. } = placement_content(&world.deck) else {
        return None;
    };
    nodes.iter().find_map(|node| match node.widget {
        Widget::TerminalView {
            font_size,
            scrolled_rows,
            ..
        } => Some((font_size, scrolled_rows)),
        _ => None,
    })
}

fn change(world: &mut World, values: &[(&str, i64)]) {
    world.deck.viewers.set_overrides(APP_ID, overrides(values));
    world.deck.session.settings_changed(&world.deck.viewers);
    world.step();
}

fn terminal_package() -> Package {
    Package::decode(PACKAGE_BYTES).expect("committed terminal package")
}

#[test]
fn st_47_a_viewer_starts_with_the_override() {
    let mut world = World::showing(
        engine_compile(),
        terminal_package(),
        b"hello world",
        overrides(&[("font_size", 20)]),
    );
    world.until("rendered", |world| shown(world).is_some());
    assert_eq!(shown(&world), Some((20, 0)));
}

#[test]
fn st_48_a_change_reaches_the_live_viewer_and_keeps_its_scroll_position() {
    let lines: String = (0..60).map(|line| format!("l{line}\r\n")).collect();
    let (compile, told) = watched_compile();
    let mut world = World::showing(
        compile,
        terminal_package(),
        lines.as_bytes(),
        BTreeMap::new(),
    );
    world.until("rendered", |world| shown(world).is_some());
    for _ in 0..3 {
        let wheel = input_of(InputEvent::Mouse {
            action: MouseAction::Wheel,
            button: MouseButton::WheelUp,
            col: 0,
            row: 0,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        });
        world.deck.input(wheel).expect("viewer takes input");
        world.step();
    }
    assert_eq!(shown(&world), Some((13, 3)), "case=scrolled");
    change(&mut world, &[("font_size", 20)]);
    assert_eq!(shown(&world), Some((20, 3)), "case=changed");
    change(&mut world, &[]);
    assert_eq!(shown(&world), Some((13, 3)), "case=reset");
    let created = told.try_iter().filter(|told| *told == Told::Created);
    assert_eq!(created.count(), 1, "case=one viewer");
}

#[test]
fn st_39_st_41_each_change_is_told_once_and_equal_snapshots_never() {
    let (compile, told) = watched_compile();
    let mut world = World::showing(compile, terminal_package(), b"hi", BTreeMap::new());
    world.until("rendered", |world| shown(world).is_some());
    let told_now = || told.try_iter().count();
    assert_eq!(told_now(), 2, "case=created and told after load");
    for (case, values, want) in [
        ("equal-to-default", &[("font_size", 13)][..], 0),
        ("changed", &[("font_size", 20)], 1),
        ("same-again", &[("font_size", 20)], 0),
        (
            "other-setting",
            &[("font_size", 20), ("scroll_speed", 50)],
            1,
        ),
        (
            "undeclared",
            &[("font_size", 20), ("scroll_speed", 50), ("x", 1)],
            0,
        ),
        ("back", &[], 1),
        ("invalid", &[("font_size", 99)], 0),
    ] {
        change(&mut world, values);
        world.step();
        assert_eq!(told_now(), want, "case={case}");
    }
}

/// The terminal as packaged before `scroll_speed` existed.
#[test]
fn st_47_an_older_package_gets_only_what_it_declares() {
    let new = terminal_package();
    let font_size = new.manifest().settings()[0].clone();
    assert_eq!(font_size.name(), "font_size");
    let manifest = Manifest::try_new_with_capabilities(
        APP_ID.to_owned(),
        "0.0.9",
        "lattice:app@1.1.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
        new.manifest().spawn().to_vec(),
        vec![font_size.clone()],
        new.manifest().queries().to_vec(),
    )
    .expect("older manifest");
    let runner = new.runner().map(<[u8]>::to_vec);
    let old = Package::try_new(manifest, runner, new.viewer().to_vec()).expect("older package");
    let (compile, told) = watched_compile();
    let both = [("font_size", 20), ("scroll_speed", 200)];
    let mut world = World::showing(compile, old, b"hi", overrides(&both));
    world.until("rendered", |world| shown(world).is_some());
    assert_eq!(shown(&world), Some((20, 0)));
    let want = SettingsSnapshot::resolve(&[font_size], &overrides(&both[..1])).expect("resolves");
    let last = told.try_iter().last();
    assert_eq!(last, Some(Told::Changed(Some(want.encode()))));
}
