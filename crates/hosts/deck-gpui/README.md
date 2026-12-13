# lattice-deck-gpui

GPUI adapter for the R4 deck renderer (decision D67).

The crate generates design tokens from `docs/design-system/tokens.json`, describes vocabulary-v0 view-tree nodes generically (`Column`, `Row`, `Text`, `Button`, and `Input`), and renders the desktop shell frame produced by `lattice-deck-model`: title bar, worker rail, worker panel, workspace, tools panel, and status bar.

It depends on `gpui =0.3.0` with default features disabled, so the library needs no display server or system package. It holds no app logic, no app-specific branch, no networking, and no WASM runtime.

## Interface

`DeckView` is a GPUI view over one `ShellFrame`, built with `DeckView::new(frame, on_input)`. `on_input` is an `InputSink`, `Rc<dyn Fn(ShellInput, &mut App) -> SinkReply>`. It receives every chrome or viewer input, routes it through `DeckModel::route_input`, and returns a `SinkReply { delivery, frame }`. The view shows `frame` after the sink returns.

```rust,ignore
use std::rc::Rc;
use gpui::AppContext as _;
use lattice_deck_gpui::{DeckView, Delivery, SinkReply};

let route = model.clone(); // Entity<DeckModel>
let view = cx.new(|cx| {
    let frame = model.read(cx).shell_frame();
    DeckView::new(frame, Rc::new(move |input, cx| {
        route.update(cx, |model, _| SinkReply {
            delivery: match model.route_input(input) {
                Ok(_) => Delivery::Accepted,
                Err(_) => Delivery::Refused,
            },
            frame: Some(model.shell_frame()),
        })
    }))
});
```

The sink runs while the view is being updated, so it never touches the view. Frames that arrive outside input handling, such as sync updates, go through `set_frame` from a spawned task or a `cx.defer` callback:

```rust,ignore
cx.defer(move |cx| {
    let frame = model.read(cx).shell_frame();
    view.update(cx, |view, cx| view.set_frame(frame, cx));
});
```

## Design

| Layer | Role |
|---|---|
| `describe` | Pure mapping from deck-model frames to descriptions: tree nodes, pane state, glyphs, notice copy |
| `render` | Thin GPUI elements over the descriptions, with click and key listeners |
| `view` | `DeckView`: the frame, the sink, and device-local input drafts |

Every presentation rule is in `describe` and is tested without a window. Window tests drive clicks and keystrokes on the GPUI test platform.

| Pane state | Rendering |
|---|---|
| ready | The interpreted main surface |
| loading, missing, incompatible | One non-interactive placeholder |
| unavailable | Header and placeholder `Viewer unavailable`, empty body (interim copy, PP-30) |
| failed | Last accepted tree at full opacity; header error square and `<app> failed` (WS-42) |
| stalled | Content at `DISABLED_OPACITY`, 1px `status/wait` border, header link bar and `stalled` (WS-32, WS-46) |
| offline, connecting, asleep | Content at `DISABLED_OPACITY`, header link glyph and label (WS-33, WS-45, WS-46) |
| focused | 1px `focus.pane` ring in `accent`, inside the pane border (WS-29) |

Draft keys are length-encoded lineages of node keys and widget variants. A submitted draft is cleared only after `Delivery::Accepted`. Disabled widgets draw at `DISABLED_OPACITY` and emit no input.

## Status

The `lattice-deck` binary (`bins/deck`) composes this view with `lattice-deck-session`. TBD: IME and cursor movement in `Input`, letter spacing, scrolling, panel widths, and a hairline token.
