# Patterns

Screen-level layouts. Each section names its canvas artboard. Behavior lives in `docs/specs/ui/`.
A chord appears here only for an action the deck builds ([specs/ui/02-input.md](../specs/ui/02-input.md), IN-25).

## Desktop workspace — artboard "Desktop / Web — Advanced workspace"

```
┌ title bar 36: lattice / account · search · sync · Add worker ─────────────┐
│ rail │ worker panel │ tabs 32                                   │ tools tabs │
│ B1   │ worker card  │ ┌ pane 1.1 ────────┬ pane 1.2 ──────────┐ │ Files Git  │
│ G2   │ + Session    │ │ shell            │ agent (TTY/Visual) │ │ Ports      │
│ MM   │ + Agent      │ │                  ├ pane 1.3 ──────────┤ │ Agents     │
│ ∗    │ SESSIONS     │ │                  │ logs               │ │            │
│      │ rows+agents  │ └──────────────────┴────────────────────┘ │            │
└ status bar 24: worker · link · path › tab › pane · ⇄ ports · ▍ waiting · utf-8 · cols×rows · shell ┘
```

- Left: worker rail + worker-scoped panel (`⌘B` hides). Sleeping worker shows "Asleep. Sessions restore when it wakes." + `Wake`.
- Center: tabs; each tab holds a split tree of panes on one worker. Layouts never span workers.
- Right: tools (`Files`, `Git`, `Ports`, `Agents`). Fluid: wraps below the center on narrow widths.
- Status bar always shows the focused pane's worker, link type, latency, and pending approvals.
- Failed instance pane ([specs/ui/01-workspace.md](../specs/ui/01-workspace.md)): header error glyph + `instance.failed` meta, body `<App> failed` centered over `bg/0`. The same note layout as a failed create.
  TBD: canvas artboard for a failed instance pane. Does it keep the last screen of the instance, or show only the note?

## Agent views — artboards "Agent session · Visual ⇄ Terminal", "Agent pane in a split"

One agent, one PTY, several views. Views share one event cursor. The PTY never stops.

| View | Trigger | Shape |
|---|---|---|
| TTY | default | Raw terminal of the agent CLI |
| Visual in place | toggle | Pane renders hook events as cards |
| Zoom | zoom action | Pane fills the center; other panes become live chips in a breadcrumb; `esc` restores |
| Mirrored to side | dock button | Pane stays TTY; right panel `Agent` tab follows focus (or pinned) in Visual |

- Visual display options: Thinking, Tool output, Inline diffs, Timestamps; density comfortable / compact.
- Agent session (full) adds a right **Run panel**: status, elapsed, tool-call count, context %, files changed, checkpoints (`Rewind`), event stream.
- Approvals answer from any view with `Y` / `A` / `N`.

## Agents overview — artboard "Right panel · Agents overview"

Right-panel `Agents` tab. Scope segmented: Session / Worker / All. Sections: AGENTS (with inline approval), TODOS (grouped per agent), COMMANDS (approve / ok / time), FILES TOUCHED (`A` `M` `read`).

## Opening content — artboard "Open as tab · drag to split · Open With …"

- File tree: double-click → tab; drag → split (drop zones show `Split right` / `Below` / `tab`); right-click → context menu.
- Context menu: Open, Open to the Right, Open Below · OPEN WITH (extensions) · Open in IDE ▸ (VS Code, Cursor, Zed, JetBrains Gateway) · Copy path · Reveal in Files.
- `+` menu: Terminal, Browser, Agent · <name>, Open file….
- Terminal link hover: Open in browser tab `↵`, Open browser to the Right, Open browser Below, Copy link. Opening forwards the port if needed.
- Terminal command `lo <file>` opens a file in a new tab.

## Extensions — artboard "Extensions"

Viewer header (28px): name · `worker:path` · `Save` (editors only) · `<Extension> ▾` switcher.
Built-in: Code editor, Markdown viewer, Image viewer, Audio player (waveform + mel spectrogram), Video player (filmstrip, frame step), Browser. Manager lists INSTALLED (toggle) and AVAILABLE (`Install`).

## Media input — artboards "Image hover · paste · voice", "Mobile — Attach image · hold to talk"

- Image file hover: preview card with name, dimensions, size; click opens; Space = fullscreen.
- Paste into agent TTY: chip `[Image #n] name · size` with P2P upload progress; CLI receives `[Image #n]`.
- Paste into Visual: attachment thumbnail in composer with remove `×`.
- Voice: mic in composer, shown only when the agent supports voice input. Desktop mic button; mobile hold to talk, slide up to lock.

## IDE access — artboard "Open in IDE · SSH access through the tunnel"

Worker panel shows `SSH access` with `ssh <worker>.lattice` and Copy. First use asks: "Allow SSH access to build-01?" with `Cancel` / `Enable & open in VS Code`. Lists live IDE sessions with origin device.

## Mobile — artboards "Mobile — …" (390×844)

Same model, thumb-first. All rows ≥ 44px. Radius `r/12` on sheets.

| Screen | Shape |
|---|---|
| Terminal | App bar (`☰` region switcher, session, worker, link, `⇄n`) · tabs · pane switcher ("pane 1/3", swipe ⇆) · terminal · global approval card · extra keys · input |
| Region switcher | `☰` opens a bottom sheet headed `Show`: `Sessions`, `Workspace`, `Tools`, 44px rows, current one `bg/3`. A pick shows the region and hides the sheet ([specs/ui/00-frame.md](../specs/ui/00-frame.md)) |
| Tab actions | Long-press a tab pill: sheet with the tab's items; `Force kill` last, danger style ([specs/ui/01-workspace.md](../specs/ui/01-workspace.md)) |
| Sessions drawer | Sessions grouped by worker · `+ New` · WORKERS (n/m online) · `Add worker` |
| Tools sheet | Bottom sheet over dimmed terminal: Ports / Git / Files / Agents |
| Add worker (proposed, D66) | Bottom sheet, `r/12`, 16px gutter: header + close · "Paste the connect info from `lattice pair`:" · paste field · `Add` (primary, full width) · status. Opens from the drawer `Add worker` |
| Agent session | Visual or Terminal · sticky approval in both · composer |
| Files as tabs | Long-press sheet: Open as tab, Open as pane, OPEN WITH, OPEN IN IDE ON DESKTOP |
| Attach / voice | Attach sheet: Paste image, Photo library, Take photo, File from worker… |

Splits become swipeable pages on mobile. Live ports open in the in-app browser; long-press copies the URL.

TBD: Mobile Add worker is a proposal. Sheet or full screen?

## Settings — artboards "Settings registry", "Settings tab", "Settings · Connectivity", "Settings · worker", "Raw settings.toml", "Mobile — Settings", "Mobile — Settings · Connectivity"

Behavior: [specs/ui/10-settings.md](../specs/ui/10-settings.md). Deck Settings (`Appearance`, `Keyboard`, `Apps ▾`) sits at the same level as a worker in the rail (`⚙` / `⌘,`); Worker Settings sits at the same level as projects in the worker panel. Neither uses a workspace tab.

```
┌ tabs: api-server · Settings ─────────────────────────────────────────────────┐
│ [search] [User | This deck] scope note                              {} TOML   │
├ tree 232 ────────┬ content (max 820) ────────────────────────────────────────┤
│ Appearance       │ Connectivity   lattice.connectivity · n settings          │
│ Keyboard         │ Connectivity     │ PATH   rows…                                              │
│ Workers ▾        │                                                           │
│   build-01       │                                                           │
│ Apps ▾           │                                                           │
│   Terminal       │                                                           │
└──────────────────┴───────────────────────────────────────────────────────────┘
```

- Header bar `bg/1`: search Input, scope Segmented control, scope note (`Not synced yet` / `Overrides User on this deck only`), `{}` secondary button.
- Tree `bg/1`, rows `row/sm`. Selected node: `bg/3` + 2px `fg/muted` left; the bar turns `accent` only while the tree has keyboard focus. Worker nodes carry their link glyph; app nodes carry an `error` count when a value fails.
- Content: section `label` heads over Settings rows. Worker pages start with the Read-only notice.
- No Status block on the deck since D66 (no home relay). The canvas artboards "Settings · Connectivity" and "· states" still draw it (TBD: redraw).
- Connectivity rows: Upgrade to direct path (`User`), Advertise IP and Listen port (`This deck`, placeholder `auto`).
- Mobile: list of grouped sections (Deck, Workers, Apps; `r/12` cards, rows at least `row/touch`) → drill-down page per section. No TOML view.
- TOML view: read-only in v1. No `Save`.
- `Keyboard`: one card of Shortcut rows per group (components.md), then `Reset all` when anything changed. Recording, warning, and refusal stay inside the row; no dialog.

## Add worker (desktop, D66) — the canvas artboard "Desktop — Add worker · invite flow · no worker · link states" still shows the old flow (TBD: redraw)

The `+` at the end of the worker rail opens a dialog over the workspace: `bg/1` + `line/strong`, 480px wide, `r/6`.

| Part | Shape |
|---|---|
| Header | `Add worker` · close (`Escape`) |
| Step 1 | "1 · Run this on the worker. It prints the pair info and waits." · read-only field `lattice pair` · `Copy` |
| Step 2 | "2 · Paste the pair info here." · multi-line text field, mono |
| Status and action | One line: status at the left, `Connect` (primary) at the right |
| Connecting | Wait bar + name + `connecting · 52 s left`; the field and `Connect` are disabled |
| Failed | Error square + `failed · <code>`; after a timeout also "Check that lattice pair still waits on the worker." |
| Success | The dialog closes; notice `paired · build-server` |

## Inline action result

An action that takes time shows its result in place, as text, on the control's own line or the line beneath it. No toast.

| Phase | Text | Glyph | Where |
|---|---|---|---|
| pending | verb + `…` (e.g. `Pushing…`, `Testing…`, `Copying…`) | `waiting` bar | next to the control that started it. The control is disabled while pending, with its reason shown inline |
| done | past tense (`Copied`, `Pushed`, `relay ok · 38ms`) + time in `fg/dim` when useful. Shown for 2 s, then the label reverts to its default | online dot or none | same place, `mono/meta`, `fg/muted` |
| failed | the error shape: `error` square + `failed · <code>` (`mono/meta`, `error`) + message (`fg`) | `error` square | same place. Stays until the next action on that control |

Rules:

- Result text replaces the pending text in the same place. It does not move the layout.
- Done text stays for 2 seconds, then the label reverts to the default (`Copy`, `Push`). Failed text does not auto-clear: it stays until the next action on that control.
- Screen readers: the result text sits in a live region (`aria-live="polite"` for done, `assertive` for failed).
- Never a toast for an action's own result. A toast is only for an event the user did not start.
- One exception: the terminal clipboard notice (components.md › Terminal overlays). A terminal has no control line, and programs copy too.

Examples (proposed copy; codes come from specs):

Example, a long action with a result row:

```
Push   [Pushing…]             (pending, button disabled)
Push   Pushed                 (done)
Push   ■ failed · <code>      (failed, button enabled)
```

Example, Copy on a command:

```
[Copy]            (default)
[Copying…]        (pending)
Copied            (done, text beside the button, mono/meta)
```


## Inline disabled reason

A disabled control shows why it is disabled as text next to it. The reason is always visible, not only in a tooltip. The control itself is dimmed by `DISABLED_OPACITY` (tokens.json › opacity, 0.4; components.md › Interaction states).

- Text: `label · reason` in `mono/meta`, `fg/dim` (4.5:1 on `bg/0`). Example: `+ Session · worker asleep`.
- Placement: right of the control on desktop, below it on mobile (at least 11px, no shorter target).
- The reason names the fix when there is one: `Worker asleep. Wake to add a session.`
- Reason text is the first thing a screen reader reads after the control name (`aria-describedby`).
- A disabled control with no reason is a bug.
- Exception: an unbuilt control (IN-25) gives its reason in its accessible label only (components.md › Interaction states).

Examples:

| Control | Reason text (proposed copy) |
|---|---|
| `+ Session` (worker asleep) | `Worker asleep. Wake it first.` |

TBD: exact disabled-reason strings for each screen. `docs/specs/ui/` owns them.
