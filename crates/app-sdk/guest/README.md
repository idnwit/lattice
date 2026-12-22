# lattice-app-guest

Guest SDK for Lattice app components. An app crate implements [`Runner`] or
[`Viewer`] on one type and exports it with [`export_runner!`] or
[`export_viewer!`]. The SDK owns the `lattice:app` WIT boundaries of
`docs/specs/app_sdk/15-wasm-runtime-wit.md` and its 1.2.0 child, so app
crates set `#![forbid(unsafe_code)]` and depend on no binding generator.

Target: `wasm32-unknown-unknown`. The worlds import nothing: no WASI, no host
function (WR-22, WA-2).

## Usage

```rust
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::view_tree::{Tone, ViewNode, ViewTree, Widget};
use lattice_app_guest::{Action, RenderEnv, Runner, Viewer, export_runner};

#[derive(Default)]
struct Hello;

impl Runner for Hello {
    type Error = &'static str;
    fn init(&mut self, _params: &[u8]) -> Result<(), Self::Error> { Ok(()) }
    fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> { Ok(()) }
    fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), Self::Error> {
        Err("unknown action")
    }
    fn state(&self) -> Node { Node::string("hello") }
}

#[derive(Default)]
struct HelloView;

impl Viewer for HelloView {
    type Error = &'static str;
    fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> { Ok(()) }
    fn render(&self, env: &RenderEnv) -> ViewTree {
        let text = format!("hello {}", env.instance());
        let widget = Widget::Text { text, tone: Tone::Default };
        let root = ViewNode { key: "root".to_owned(), parent: None, widget };
        ViewTree { vocabulary_version: 0, nodes: vec![root] }
    }
    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, Self::Error> {
        Ok(vec![Action::new("pressed", event.key.clone().into_bytes())])
    }
}

// One world per module: the runner crate exports `Hello`, and a separate
// viewer crate invokes `export_viewer!(HelloView);`.
export_runner!(Hello);
```

## Version 1.1.0 capabilities

The 1.0.0 API above is unchanged. 1.1.0 guests implement the same
[`Runner`]/[`Viewer`] traits and export them with [`export_runner_v1_1!`] /
[`export_viewer_v1_1!`] (aliases [`export_runner_1_1!`] /
[`export_viewer_1_1!`]). The additive trait methods have defaults:
`Runner::state_delta`, `Runner::process_event`, and `Runner::query`;
`Viewer::settings_changed` and `Viewer::query_result`.

Host calls are exposed as:

- [`process`]: typed `ProcRef`, `Size`, `Signal`, `ExitStatus`,
  `ProcEvent`, `ProcessError`, and `spawn`, `write`, `resize`, `signal`,
  `finish`.
- [`viewer_host`]: `settings_snapshot`, `effect`, `write_clipboard`,
  `notify`, `open`, `query`, and `queue_query`.

Host imports resolve only in components exported with the 1.1.0 macros.

## Version 1.2.0 capabilities

The 1.2.0 worlds add the runner-only read-only `fs-host` import and keep
every 1.1.0 export unchanged. Export with [`export_runner_v1_2!`] /
[`export_viewer_v1_2!`] (aliases [`export_runner_1_2!`] /
[`export_viewer_1_2!`]). [`fs_host`] exposes the typed `Entry`, `EntryKind`,
`DirListing`, and `FsError` mirror and `read_dir`, `stat`, `read_text`.
The internal 1.2.0 bindings use their own WIT copy with renamed worlds
`viewer-guest-v12` and `runner-guest-v12`; component interface and export
names remain exact.
The internal 1.1.0 bindings use a copy of the normative WIT whose worlds are
renamed only in the world declarations (`viewer-guest`, `runner-guest`) so
wit-bindgen's exported macro names do not collide with the 1.0.0 worlds;
component interface and export names remain exact. A parity test asserts
that only the world names differ.

## Version 1.3.0 async capabilities

The 1.3.0 runner world lifts every runner export async and adds typed async
`fs` and `net` capability imports. Implement [`AsyncRunner`] and export with
[`export_runner_v1_3!`] (alias [`export_runner_1_3!`]). The [`fs`] module
exposes `File` implementing `futures::io::{AsyncRead, AsyncWrite, AsyncSeek}`
plus typed metadata and atomic write calls. The [`net`] module exposes
`TcpStream` implementing `futures::io::{AsyncRead, AsyncWrite}` over outbound
TCP. [`spawn`] and [`JoinHandle`] run tasks concurrently with the active
export and cancel and join them when the export ends; `spawn` is backed by
`wit-bindgen` async-spawn. The 1.3.0 bindings live in `abi_v1_3.rs` with a
WIT copy whose worlds are renamed `viewer-guest-v13` and `runner-guest-v13`.
These additions sit behind the opt-in `async` Cargo feature so frozen 1.0
consumers keep their exact dependency closure.

## Design

| Part | Owns |
|---|---|
| [`Runner`] | `init`, `load`, `intent` on raw bytes; `state` as a typed root `Node` the SDK encodes |
| [`Viewer`] | `load` on raw bytes; `render` to a typed `ViewTree`; `handle`, or `handle_mut` for local view state, of a decoded `InputEventRecord` |
| [`RenderEnv`], [`Action`] | Typed copies of the WIT `render-env` and `action` records |
| `view_tree`, `input_events`, `sync_state` | Re-exported contract crates, so apps depend on this crate only |
| State cell | The one app value of a component instance |
| Export macros | The component exports and component-type section, expanded in the app crate |

- Each app error becomes the guest error string through its `Display` text.
- Event bytes failing the input-event contract return [`INVALID_INPUT_EVENT`]
  before the app sees them.
- The state cell starts empty and holds `T::default()` from the first
  export. It is a `thread_local` `RefCell`: a component instance is
  single-threaded and WR-33 serializes every invocation. A nested access
  returns the error `guest state is busy`.
- A module exports exactly one world. Invoke one export macro per `cdylib`.
- A renamed dependency on this crate works. The export macros reach every
  item through `$crate`; the fixed `::lattice_app_guest` runtime path of the
  generated bindings resolves only inside this crate.

## Safety

The only unsafe code is the `wit-bindgen` output in `src/abi.rs` and its
nested `src/abi_v1_1.rs` and `src/abi_v1_2.rs` modules, under the crate's single
`#[allow(unsafe_code)]` on `mod abi`. Its module documentation carries the
SAFETY argument. The export macros expand `#[unsafe(export_name)]` functions
in the app crate; `forbid(unsafe_code)` there does not fire on code from an
external macro (`.rules/engineering.md`, Lints).

## Regeneration

Committed components built with this SDK, such as the demo package, record
this crate in their source hash. Changing any file here requires their
`regen.sh`.
