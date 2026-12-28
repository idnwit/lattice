# Components

Desktop density shown. On touch, every interactive row grows to `row/touch` (44px).
Token names refer to [tokens.md](tokens.md).

## Button

| Variant | Fill | Border | Text | Use |
|---|---|---|---|---|
| primary | `accent` | none | `accent/ink`, 600 | One per surface. `Commit`, `Allow`, `Copy` |
| secondary | `bg/2` (hover `bg/3`) | `line/strong` | `fg`, 500 | `New session`, `Always` |
| ghost | transparent | none | `fg/muted` | `Cancel`, `Deny`, `Disable all` |
| danger | `danger/bg` | `danger/border` | `error` | `Kill session` |
| icon | `bg/2` | none | `fg` | Square, needs `aria-label` |

- Hover: secondary `bg/3`, ghost `bg/2`. Primary and danger keep their fill on hover and press; they show focus only.
- Height `row/sm` (28) default, 22–24 inside rows, `row/md` (32) in forms.
- Radius `r/3`. Labels are verbs. A shortcut hint may follow the label: `Commit 2 files ⌘↵`.

## Key / chord (`kbd`)

OpenMono Nerd 11px, `bg/2`, 1px `line/strong` border with 2px bottom, `r/3`, padding 1×6px.

A chord label names the live binding on the running platform ([specs/ui/02-input.md](../specs/ui/02-input.md), IN-24): macOS glyphs (`⌘T`) on macOS, words (`Ctrl+Shift+T`) elsewhere. A list of several chords separates them with ` · `. Chords written elsewhere in this file use the macOS form.

## Input

- Height `row/md`, `bg/1`, 1px `line/strong`, `r/3`. Mono font for machine values (worker name, paths). Placeholder text uses `fg/dim`.
- Caret: 1px `accent` vertical bar rendered inline at the cursor position (at the start of placeholder text when empty, or immediately after the entered text).
- Multi-line fields (such as the Add worker payload box): wrap text within the field bounds, keep top and bottom padding (`sp/2`), scroll or expand cleanly without clipping lines, and top-align an adjacent primary button.
- Focus: border becomes `accent`. No glow, no outline.
- Hover: border `fg/dim` (`tokens.json` › color `fg/dim`).
- An error border (`state/error`) wins over focus and hover.
- Always wrapped in a `<label>`.

## Toggle (switch)

30×16 track, 12px knob `fg`. On: track `accent`, knob right. Off: track `line/strong`.
Hover: border `fg/dim` (`tokens.json` › color `fg/dim`).
Role `switch` with `aria-checked` and an `aria-label` naming the target.

## Segmented control

Container `bg/0` + `line`, `r/4`. Segment 24px high; selected `bg/3` + `fg`, others `fg/muted`.
Used for: TTY / Visual, Session / Worker / All.

## Tabs (terminal)

- Bar height 32, `bg/1`. Tab: mono 12px, padding 0 10–12px, right divider `line`.
- Active: `bg/3` + `inset 0 2px 0 accent`, text `fg`. Inactive: `fg/muted`.
- Content: state glyph (busiest pane) + name + `▦n` (pane count, `fg/dim` 10px) + close button (`×`) on hover/focus. File tabs show a type icon (`{}` `♪` `▶` `◎` `¶` `▣`) and `●` when unsaved.
- Trailing `+` sits immediately after the last tab (not pinned to the far-right edge) and opens the App picker (`08-app-picker.md`) or New-tab menu.
- Right-aligned `tabtools` holds split triggers (`Split right ⌘D`, `Split down ⌘⇧D`).

## Tool tabs (right panel)

Text tabs `Files · Git · Ports · Agents`. Active = `fg` + `inset 0 -2px 0 accent`. Optional count badge (mono 10px). The Agents badge is `waiting` color when approvals pend.

## Pane header

Height 26–28, mono 11px, `bg/1`. Content: state glyph, pane id (`1.2`), worker, cwd, process (`· cargo watch`), optional agent name in `agent` color.
Focused pane: 1px `accent` ring. Others recede to `fg/muted`. No close buttons — `⌘W`.
Focus ring: `focus.pane` (inset, `accent`). It sits inside the pane border, so a state border never hides it.

| Pane state | Treatment (interim, specs/ui/01-workspace.md WS-32–WS-46) |
|---|---|
| stalled | Content at `DISABLED_OPACITY`. 1px `status/wait` pane border. Header: bar in `status/wait` + `stalled` |
| offline, connecting, asleep | Content at `DISABLED_OPACITY`. Header: the link glyph + label (specs/ui/03-feedback.md) |
| failed | Last accepted content at full opacity. Header: `error` square + `<app> failed` |

TBD: `DISABLED_OPACITY` is the only opacity token. Does stale content need its own dim token?

## Session row

Grid `14px 1fr auto auto`, height 28. Glyph · name (mono 12) · port chip `⇄ n` · tab count.
Selected: `bg/3` + `inset 2px 0 0 accent`. Agents nest below their session, indented, with their own glyph and meta (`approve`, `15/40`, `done 2m`).

## Port chip

Mono 10px, text `accent`, 1px `accent/border`, `r/2`, padding 0 4px. Content `⇄ n` = enabled forwards in the session. Click opens the Ports tool.

## Worker card

Padding 12, `bg/1`, `line`, `r/4`.
Row 1: state glyph, name (mono 600), OS/arch (`mono/meta`), link + latency right (`direct · 18ms`).
Row 2: Worker stats widget (below).
Row 3: agent chips — running: `agent/bg` fill, `agent/fg` text, diamond; idle: `bg/2`, `fg/muted`.

### Worker stats widget

Row, height `row/sm`: CPU, RAM, and disk `/`, each a 12px icon plus a whole percent (`mono/meta`), then a caret (`▸` collapsed, `▾` expanded). The whole row is one button. Rules: [specs/apps/06-worker-stats.md](../specs/apps/06-worker-stats.md) › Widget.

| Level | Shown percent | Icon and text | Mark after the text |
|---|---|---|---|
| normal | < 85 | `fg/muted` | none |
| high | 85–94 | `waiting` | bar |
| critical | ≥ 95 | `error` | error square |
| missing | none, shows `—` | `fg/muted` | none |

Expanded: a 1px `line` divider, then one `row/xs` row per mount: path (`fg/term`, truncated with `…`), mark, percent. The path never takes the level color. More than 8 rows scroll inside the card.
Collapsed rail: a `row/key` wide tile stacks the same three values, icon and mark above the percent; no expansion.

## Title bar

Height `36`, `bg/1`, 1px `line` bottom border. Left: `8×15px` `accent` vertical brand mark + `lattice` (`heading`) + `/ <account>`. Center: command-palette trigger (`bg/2`, `line/strong`). Until the palette exists it is disabled as an unbuilt control (below): no `⌘K` chip. Right: sync status (`status/live` + `synced`) + secondary `Add worker` button. Never displays worker-scoped content.

## Worker rail

Width `52px`, `40×40px` entries (`r/6`). Vertical list of 2-letter monograms (`B1`, `G2`, `MM`) plus `∗` (all workers). Each shows a state glyph and a `waiting` count badge. `⌘1–9` selects.
A worker entry's state glyph is its connection status: connected, connecting, or offline, each a distinct shape and hue: connected `status/live` (green: filled dot for direct, ring for relay), connecting or stalled `status/wait` (amber, bar), offline `status/alert` (red, error square) (proposed; [specs/ui/pairing-connectivity.md](../specs/ui/01-pairing-connectivity.md)).
The Settings button (`gear` icon, same size as a rail entry, `r/6`, `aria-label="Settings"`) is pinned to the bottom, below a 1px `line` divider `sp/6` wide. Active (Settings tab focused): `bg/2` + 1px `line/strong` border + 2px left bar in `fg/muted` (≥ 3:1 non-text contrast on `bg/0`). Never `accent`: accent marks focus, cursor and primary action only. The active worker's entry uses the same selected look (Interaction states).

## Port row

Grid `1fr auto 34px`, height 36.
`:remote → localhost:local` (mono 12) over `label · meta` (11px dim). State text: `live` (online), `off` (dim), `conflict` (error). Toggle at right.
Auto-detected listeners appear dimmed until enabled. A conflict stays off and cannot be toggled.
Header: session name, `n/m on`, `Enable all`, `Disable all`. Footer: `+ Forward port… ⌘⇧P`.

## Git change row · file row

Mono 12, height 24 (file tree 22). Path · `+a −d` (dim) · mark letter in diff color.

### File tree

- Indent: 12–14px per level.
- Directory rows: `▾`/`▸` carets (`fg/muted`) + `fg` label.
- File rows: clean glyph-width spacing (no `·` bullet) + `fg/muted` or `fg` label.
- Symlink rows: `fg/muted` label + `@` badge.
- Selected row: `bg/3` fill + `fg` text, plus a sharp `2px` `accent` left bar (`r/0`) when focused/active (matching `PROJECTS`).
- Dirty indicator: `●` (`diff/modified`) is reserved strictly for dirty/modified state, never for selected.
- Header: when `TOOLS` holds one fragment, render a single compact header (`FILES` + compact `↻` refresh button) with a full-bleed `border-b` hairline aligned with `PROJECTS`.

## Command palette (`⌘K`)

Overlay `r/6`, `bg/1`, `line/strong`, shadow overlay. Input row 40px with `❯` and block cursor in `accent`.
Result rows 30px: label · group (`pane`, `worker`, `agent`) · chord. Selected row `bg/3`.

## Context menu

Overlay style as palette. Items 28px with optional icon and chord. Section heads use `label`. Separators `line`.
Tab, session, and project rows expose utility actions via context menu (or inline menu button): `Rename`, and `Close` / `Delete` (or `Kill session`). A tab row adds `Force kill` with its chord as the last item. Tab and session rows also offer `Open in new window` after `Rename`, which reads `Bring back` while the row's content is in another window.
A destructive item (`Force kill` / `Kill session`) sits last, after a separator. It uses `danger/bg`, `danger/border`, `error` text, and the error square. On mobile the items open as a bottom sheet of 48px rows. The destructive row uses the danger button style.

## Moved placeholder

Rules: [specs/ui/14-windows.md](../specs/ui/14-windows.md). It fills the place whose content is in another window: `Shown in another window` in `fg/muted`, then one primary `Bring back` button of height `row/sm`, centered, gap `sp/2`.
A detached window has no title bar of its own below the OS one. It shows its content and the status bar.

## Terminal overlays

Rules: [specs/ui/12-terminal-overlays.md](../specs/ui/12-terminal-overlays.md) and [specs/app_sdk/01-view-tree-terminal-view.md](../specs/app_sdk/01-view-tree-terminal-view.md). No shadow and no motion.

| Part | Shape |
|---|---|
| Selection | `accent/border` fill under the text. A tone under 4.5:1 on the fill draws in `fg` |
| Overlay stack | Bottom right of the pane, inset `sp/4`, gap `sp/2`. The notice sits above the button |
| Box | Height `row/md`, padding `0 sp/3`, `bg/2`, 1px `line/strong`, `r/3`, `body`, `fg` |
| New-lines button | Box. `↓ 24 new lines`. Hover `bg/3`, pressed `bg/4`. Never a focus stop |
| Clipboard notice | Box. `status/live` dot, gap `sp/2`, `Copied from build-01 · 78 characters`. Ignores the pointer. 2 s |

## Toast

`bg/2`, `line/strong`, `r/6`, padding 10×12. Glyph · message (bold object name) · one secondary action (`Review`).

## Approval card

Appears on any surface where an agent waits.
`waiting` bar glyph + title (`Approval needed · shell command`) + command in mono + buttons `Allow Y` (primary), `Always A` (secondary), `Deny N` (ghost).
Row variant in lists: `waiting/bg` fill.

## Agent run summary (Visual)

- **Prompt bubble**: `you` + timestamp + origin device.
- **Thinking**: collapsed by default, `Thinking · 6s —` + text.
- **Tool group**: `▸ Explored 3 files · Read ×3 · 0.4s`, expands to rows.
- **Plan**: `Plan 3/5` checklist. Done = accent-filled box + strike; doing = accent outline; todo = `fg/faint` outline.
- **Edit card**: `M path +a −d` + `Open` / `Revert` + inline diff (optional).
- **Run card**: `❯ cmd` + `5 passed` + `exit 0 · 7.9s` + tail of output.

## Sync and link indicators

| Glyph | Text | Meaning |
|---|---|---|
| online dot | `sync · up to date` + counts | All state pushed |
| waiting bar | `sync · syncing` + what | Push in progress |
| error square | `sync · offline` | P2P still works, list may be stale |

Wording: [specs/ui/navigation-shell.md](../specs/ui/00-navigation-shell.md).

## Relay RTT level

Not drawn by the deck since D66 (it has no home relay); kept for a later use of the glyph.

`signal-bars` glyph + `mono/meta`: `relay rtt · 23ms`. Four levels, filled-bar count + hue (tokens.md › Relay RTT level): `rtt/good` 3 bars, `rtt/fair` 2, `rtt/poor` 1, `rtt/down` empty bars with a cross. Never a dot or ring: those mean link type. The down level reads `relay · down` or the registration state (`registering`, `failed · <code>`). `aria-label` names the level and the value.

## Status notice (proposed)

Not drawn by the deck since D66 (no relay Status block); kept for a later use.

One line inside the Connectivity Status block, under the peers. Shape of the Link notice, on `bg/0` so it stands off the `bg/1` block. Content: state glyph + text, no action. The glyph carries the kind: `waiting` bar for a warning (a live relay change), `error` square for a stop (no path: relay none with direct off). Texts: [specs/ui/pairing-connectivity.md](../specs/ui/01-pairing-connectivity.md).

## Link chip

Height `row/xs`, `bg/1`, 1px `line`, `r/3`, `mono/meta` in `fg/muted`. Content: link glyph (online dot for direct, relay ring for relay) + `direct · 18ms` or `relay · 64ms`; a relay link appends `· via <relay host>`. Used in Settings › Connectivity › Status and the worker settings header.
A `stalled` link shows the `waiting` bar + `stalled · relay`, with no RTT.

## Link notice

One line in a pane, above its input. `bg/1`, 1px `line/strong`, `r/3` (mobile `r/12`), margin `sp/2`, padding `sp/2` × `sp/3`, text 12px `fg` (mobile 13px; desktop 12px is not a token). Content: state glyph + text + the last 3 inputs in `mono/meta` `fg/muted`. Lost variant ends with a ghost `Dismiss` (mobile ≥ 44px). Texts and rules: [specs/ui/pairing-connectivity.md](../specs/ui/01-pairing-connectivity.md) › Input notices.

## Settings row

Grid `minmax(0, 1fr)` and `settings/control`, gap `sp/6`, padding `sp/3` (`sp/4` left), bottom `line/subtle`. Rows sit in a `bg/1` card with 1px `line/strong`, `r/6`. Mobile: one column, min height `row/touch`.

| Part | Shape |
|---|---|
| Title | `body`, `fg`, 600, after a dim breadcrumb (`Terminal › `) |
| Key id | `mono/meta` (`dev.lattice.terminal.font_size`). Selectable as a whole: while selected, `accent/border` fill and `fg` text |
| Description | `body`, `fg/muted` |
| Control | Per type ([specs/ui/10-settings.md](../specs/ui/10-settings.md)): Toggle, stepper, dropdown, Input, chips. Height `row/md` |
| Stepper | `−`, value in `mono/ui`, `+`, gap `sp/2`. The buttons are secondary, `row/md` square, and disabled at their bound |
| Not saved line | `error` square + text in `state/error`, above the card |
| Scope tag | Optional `label`-style chip (`User`, `This deck`) on rows that allow a device override |

States:

| State | Shape |
|---|---|
| default | as above |
| modified | 2px left bar in `fg/muted`, inset `r/6` at both ends, + `mono/meta` text `modified · default <value>` in `fg/muted`. No dot, no state hue: the text carries the meaning. Reset `↺` (ghost icon button, `aria-label="Reset <title>"`) before the control |
| error | Control border `error`. Under it: `error` square glyph + code (`mono/meta`, `error`) + message (`fg`). The stored value stays in effect |
| read-only | Value in a box with a 1px dashed `line/strong` border on `bg/0`, `lock` icon, mono `fg/term`. No focus ring, `aria-readonly="true"` |

## Shortcut row

One row of the Keyboard page ([specs/ui/11-shortcuts.md](../specs/ui/11-shortcuts.md)): action name, chord chip, buttons. Min height `row/key`, bottom `line/subtle`. Rows sit in a `bg/1` card with 1px `line/strong`, `r/6`, one card per group under its `label`.

| Part | Shape |
|---|---|
| Action name | `body`, `fg` |
| Chord chip | Key / chord with `fg` text. While recording, warning, or refused: `accent` text and border |
| Hint | `mono/meta`, `fg/dim`: `changed`, or what the Option key does |
| Buttons | `Reset` (ghost, only when not default), `Change` (secondary) |
| Warning line | `waiting` bar + text in `state/waiting`, then `Cancel` (ghost) and `Use anyway` (secondary) |
| Refused line | `error` square + text in `state/error`, then `Cancel` (ghost) |
| Not saved line | `error` square + text in `state/error`, above the cards |

## Read-only notice

`bg/1`, 1px `line/strong`, `r/6`, padding `sp/3`. `lock` icon · bold lead ("Read-only on the deck.") · hint · the command (Invite command style, `❯ lattice config set <key> <value>`) with `Copy ⌘⇧C` · source meta (`from <path> · read 12s ago`, `mono/meta`).

## Invite command

Mono 12px, `bg/0` + `line`, `r/4`, padding `sp/3`, wraps anywhere. Text such as `lattice config set <key> <value>` with the accent `❯` before it. `Copy` beside it. No longer used by Add worker (D66): the deck pastes connect info instead of copying a command.

## Progress meter

3px track `line`, fill `accent` (plans) or `fg/muted` (resources). Paired with mono 10px value (`3/4`).

## Mobile extra keys

Row height `row/key` (40). Keys: `esc tab ctrl alt ← ↑ ↓ →`. Latched modifier (`ctrl`) shows `bg/3` + `accent` text.

## Interaction states

Applies to every clickable or focusable element: button, segment, rail entry, tab, tool tab, session row, menu row, toggle, input, link, card action.

| State | Shape | Token |
|---|---|---|
| default | as the component's table above | per component |
| hover | fill `bg/2` on rows, menu items, rail entries, icon buttons. Links use `accent/hover` text | `bg/2`, `accent/hover`. Timing: `motion/hover` (80) |
| focus | 1px inset accent ring, the same ring the focused pane uses. No glow, no outline, no shadow | `focus.pane` (`inset 0 0 0 1px {accent}`). Tabs and tool tabs keep their bar: `focus.tab` / `focus.toolTab`. Rows keep their bar: `focus.row` |
| pressed | fill `bg/4` (`#262C31`, one step lighter than `bg/3`). Selected stays `bg/3`. Pressed never uses `accent` |
| selected | fill `bg/3` + the component's selected mark (text `fg`, bar, or ring) | `bg/3` |
| disabled | opacity `DISABLED_OPACITY` (tokens.json › opacity, 0.4) on the control. Plus a reason as text next to the control, always visible (see patterns.md › Inline disabled reason). Not focusable unless it explains itself | none |

Unbuilt control: a visible control whose action is not implemented (IN-25). It takes `DISABLED_OPACITY`, has no hover, focus, pressed state, or pointer cursor, is not focusable, shows no chord label, and ends its accessible label with `(not yet available)`. It has no visible reason text. Today: the title bar search entry and the rail `∗` entry.

Rules:

- Hover uses `bg/2`, except a secondary button, which hovers on `bg/3` because it rests on `bg/2` (owner decision). Selected uses `bg/3`, except a worker rail entry (`bg/2`, below). Other hovers never use `bg/3`. The App menu row used `bg/3` for hover and is fixed to `bg/2`.
- Focus is the only accent on a control. Accent marks focus, cursor, and primary action only.
- State is shape + hue, never hue alone. Selected has a shape (fill and bar or ring), not only a colour change. Disabled is shown by opacity and by its text reason, not by colour.
- Every state change for a focusable element has a keyboard path. Focus is visible on keyboard use.
- Inert look is a bug. A control that looks live must have hover, focus and pressed. Covered in this section: TTY / Visual segmented control, worker rail entries, `+ Session` and `+ Agent` on worker cards.
- Mobile: each state applies at `row/touch` (44px). Hover is not used on touch; press replaces it.

### Per component

| Component | Must have |
|---|---|
| Button (all variants) | default, hover, focus, pressed, disabled + reason |
| Segmented control (TTY / Visual, Session / Worker / All) | each segment: default, hover, focus, pressed, selected, disabled. Selected is `bg/3` + `fg` |
| Worker rail entry (`B1`, `∗`, Settings) | default, hover (`bg/2`), focus ring, pressed, selected (`bg/2` + 1px `line/strong` border + 2px left bar in `fg/muted`, never `accent`; owner decision), disabled |
| Worker card action (`+ Session`, `+ Agent`) | default, hover, focus, pressed, disabled + reason (e.g. `Worker asleep`) |
| Session row, tool tab, tab | default, hover, focus, pressed, selected (per the component's own mark) |
| Menu row (context menu, App menu, palette result) | default, hover `bg/2`, focus, pressed, selected `bg/3`, disabled + reason |
| Toggle, input | default, hover (border `line/strong` to `fg/dim`), focus (border `accent`, per Input), disabled + reason |

Hover border for inputs and toggles is `fg/dim`, the existing `tokens.json` color (`#838C93`, "Meta, hints"). Confirmed by the owner; no new token.

Action result (patterns.md › Inline action result): only the caller sets `pending`, then `done` or `failed`. The library does not set pending on press, so a caller that never reports leaves no result line.
