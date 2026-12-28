# lattice-deck-gpui

GPUI adapter for the deck renderer (decision D67).

The crate generates design tokens from `docs/design-system/tokens.json`, describes vocabulary-v0 view-tree nodes and v1 `Lines` and `Terminal` widgets generically (`HostView` stays an empty non-interactive placeholder until a host-view handler lands), and renders the desktop shell frame produced by `lattice-deck-model`: title bar, worker rail, worker panel, workspace, tools panel, and status bar.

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

`DeckView::write_viewer_clipboard` writes the text of the focused pane's viewer and shows the confirmation on it; the caller checks which pane is focused, and the view drops the write while its window is in the background (EF-31). Selection, the new-rows button, the notice, and pointer drags of a terminal are drawn and handled here (`docs/specs/ui/12-terminal-overlays.md`).

`DetachedWindows<K>` is an entity that shows any view in an OS window of its own: `open(key, title, view)` and `close(&key)`. It emits `WindowGone::Closed` when the user closes a window and `WindowGone::Failed` when the platform cannot open one, so the host can put the content back. It knows nothing about the content; another region needs only a key, a view, and a placeholder.

A detached window holds another `DeckView`, given a frame from `DeckModel::window_frame`. The view then draws only the content and the status bar, or the placeholder where content is shown elsewhere (`docs/specs/ui/14-windows.md`). `DeckView::following` copies shortcuts and scroll speed from the main view and keeps them in step; `DeckView::with_activation` tells the host which window became active.

The `fonts` module embeds the OpenMono Nerd TTF files at `assets/fonts/openmono-nerd/`; call `fonts::register_fonts(cx.text_system())` before opening a window so the `mono` token family resolves. Tests and headless captures that create a real text system register the same bytes.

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
| unavailable | Header and placeholder `Viewer unavailable`, empty body (interim copy, PP-48) |
| failed | Last accepted tree at full opacity; header error square and `<app> failed` (WS-42) |
| stalled | Content at `DISABLED_OPACITY`, 1px `status/wait` border, header link bar and `stalled` (WS-32, WS-46) |
| offline, connecting, asleep | Content at `DISABLED_OPACITY`, header link glyph and label (WS-33, WS-45, WS-46) |
| focused | 1px `focus.pane` ring in `accent`, inside the pane border (WS-29) |

Draft keys are length-encoded lineages of node keys and widget variants. A submitted draft is cleared only after `Delivery::Accepted`. Disabled widgets draw at `DISABLED_OPACITY` and emit no input.

Box-drawing and block characters are not drawn by the font: `describe` maps them to device-pixel geometry and one canvas per grid paints it, together with the cell backgrounds (VT-62, VT-63).

A second canvas paints the text. `describe` groups neighbour ASCII cells of one style into a batch that is shaped once; any other cluster is its own batch. Each glyph is placed and clipped by its own cell (VT-95), and batches are shaped without ligatures (VT-96).

`Lines` and `Terminal` follow `docs/specs/app_sdk/01-view-tree-v1.md`: monospace cells use the shared cell model (wide clusters span two cells), tones resolve through token roles (`fg`, `fg/muted`, `fg/term`, `fg/dim`, `accent`, `bg/0`, `ansi[0..16]`) or data-derived `Rgb`, and run attribute bits map to bold, dim, italic, and underline. `font_size` is protocol settings data resolved to 8–32 (default 13); cell box metrics derive from it and the token `mono/term` line ratio, with a documented 0.6em advance constant for the bundled OpenMono Nerd font because `tokens.json` has no advance token. Cursors draw in `accent` with `accent/ink` inverse text for blocks; default/block/underline/bar shapes and blink are carried, while v1 renders a steady cursor (motion/terminal = 0). Terminal panes fill their placement surface and clip overflow; the terminal surface is a focusable tab stop whose events flow through the existing sink, and focusing a placement moves keyboard focus to its terminal. First layout, focus gain, and layout changes measure the surface into clamped cells and emit a coalesced `Resize` before later key, paste, or mouse input, suppressing unchanged cell counts. Keys map to `InputEvent::Key` (named keys, F1–F12, Unicode scalars, and repeat key-downs as `Key`), the deck keeps the chords of the live bindings in `shortcuts` (`docs/specs/ui/11-shortcuts.md`), Alt+Left/Right, and the unbuilt Super/Command chords of IN-1; other keys retain their modifiers and bare Ctrl passes (IN-20). The paste binding reads the clipboard into `Paste`, the copy binding sends `meta+c`, and the scroll bindings send the default scroll keys. On macOS, Option is Alt unless the user chose text. Pointer and wheel events map focused cell coordinates, buttons, actions, and modifiers into `Mouse`, with one wheel `Mouse` per whole row or column scrolled (VT-83 to VT-94), at the `ScrollSpeed` the host gives (VT-97); the view tree carries no `mouse_mode`, so the terminal viewer ignores mouse input while reporting is inactive (IE-58). Selection belongs to the terminal viewer. `Lines` accepts no input. Input never predicts or mutates terminal output or state. The focused terminal or text field registers a GPUI `InputHandler` (`docs/specs/ui/13-input-methods.md`): commits become one `Key` per scalar value or draft text, composing text is drawn underlined at the cursor and never sent, and on macOS plain printable keys reach the handler through the platform text system.

The worker panel renders the project tree of `docs/specs/ui/07-projects.md`: a `PROJECTS` header with `+ Project`, known project rows with name and folder, nested selectable session rows, a `+ Session` entry under each known project row, synthetic rows labelled by their opaque id (interim), and the PS-7 empty state with its single `+ Project` recovery action. The tree and empty state stay hidden until `/projects` is confirmed. The selected session row and active workspace tab use the design system's selected treatment; session create waiting and failure render as token-backed inline status rows beneath their project row (interim copy). The workspace renders only the selected session's active tab with a tab bar whose rows select tabs; a selected session with no active tab shows an interim empty-state placeholder without a tab bar plus the WS-53 `Open app` action opening the picker for a new tab in that session (AP-32). The tab-bar `+` opens the app picker for a new tab (WS-6), and a zero-placement active tab shows the WS-9 empty state with `Open in this pane` opening the picker for that existing tab. The picker is a centered occluding modal dialog of `docs/specs/ui/08-app-picker.md` listing host-supplied entries with name/id/mode metadata, the AP-4 empty state when entries are empty, pending and inline stable-error rows, keyboard focus and Tab containment, Escape close, disabled entries while pending, and focus restoration after close. Session rows and tab rows use the token-backed `focus/row` and `focus/tab` focus marks, while buttons keep the `focus.pane` ring. The create-project dialog names its target worker, has exactly two labeled fields (name and folder on worker) with text-input roles and aria labels/placeholders, shares the input, button, status-glyph, focus-ring, and overlay-occlusion helpers with the add-worker surface, and supports typed value, backspace, the clipboard paste chord, Tab containment, Enter/Space button activation, Enter submission, and Escape close with focus restoration after the closing frame renders (falling back to the header `+ Project` when the PS-7 empty-state action disappeared). Over-bound drafts show an interim inline `failed · project.bounds_exceeded` status, disable Create with an inline reason, and emit nothing. The add-worker dialog (`docs/specs/ui/09-add-worker.md`) shows the command `lattice pair` with `Copy`, the pair info field, and `Connect` (disabled while the field is empty). While `Connecting`, the field and `Connect` are disabled and a `state/waiting` bar, the worker's name, and `connecting · <n> s left` count down once per second on the background executor's clock; the timer exists only while that is shown. A failure shows the `state/error` square and `failed · <code>` with the field border, keeps the text, and after `pair.timeout` advises checking the worker. `DeckView::show_paired_notice` shows `paired · <name>` above the status bar for 2 s. Close, `Copy`, field, and `Connect` are focusable with modal Tab containment; closing restores the replaced focus scope, falling back to the rail `+`. `Tab` outside the modal is handled by the view because GPUI 0.3 binds no default Tab chord. Session rows, `+ Session` rows, workspace tab rows, the tab-bar `+`, the WS-53 `Open app` action, the WS-9 `Open in this pane` action, and the picker close/entry controls are focusable button/tab controls with click and Enter/Space activation; shared buttons expose Button role and aria labels, and picker entries expose disabled labels/reasons while pending. General chrome controls outside these surfaces are not yet tab stops, except the `+ Project` action.

## Status

The `lattice-deck` binary (`bins/deck`) composes this view with `lattice-deck-session`. TBD: inline Copy pending/done/failure feedback needs a host clipboard-outcome report (patterns.md › Inline action result); cursor movement in `Input`, letter spacing, scrolling, panel widths, and a hairline token.

The `Deck · Keyboard` page edits the bindings. The host passes the loaded `Shortcuts` and a `ShortcutStore` to `DeckView::with_shortcuts`; the view does no file I/O. While a row records, every key press is captured before any other handler. Focus loss or leaving the page ends the edit.

The `Deck · Terminal` page shows the `AppSettings` rows of the host (`docs/specs/ui/10-settings.md` › App settings rows). `DeckView::with_app_settings` takes them with an `AppSettingsSink` that applies one `SettingEdit` and answers with the new rows and scroll speed. The view knows no app id and does no file I/O.
