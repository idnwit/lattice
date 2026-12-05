# 03 — Agents

Status: draft
Owns: agent lifecycle, views, hook rendering, approvals, run panel, overview, and media input.

Canonical chords live in [keyboard.md](keyboard.md).

## Design

A coding agent is one worker-side CLI process with multiple deck-side presentations.

```text
agent process on worker
   ├─ TTY view
   ├─ Visual in place
   ├─ Zoom
   └─ Mirrored visual panel
```

| Principle | Contract |
|---|---|
| App instance | Agent UX exists only for managed `coding_agent` instances |
| Shared cursor | Views of one instance share one event cursor |
| Approval | `waiting` is visible everywhere approval can be answered |
| Input artifacts | Images and voice drafts require explicit review/send |
| Mobile | Approvals stay sticky; composer remains reachable |

## Details

### Concept

An agent is a `coding_agent` app instance on a worker. Its CLI runs in a PTY.
Agents open only from deck UI. Running the CLI in a shell gives no agent UX.

Agent states are `working`, `waiting`, `idle`, `done`, and `error`.

Completion raises a toast:

```text
Agent `refactor-auth` finished on build-01 · 12 files
```

The toast offers `Review`.

### Lifecycle

- `+ Agent` or the `+` menu starts an agent in a new pane.
- The deck sends `create` for the agent app.
- v1 has no params form. The agent starts in the session cwd.
- The PTY keeps running while views change.
- All views share one event cursor.

TBD: params form for env, model, and first prompt.

### Views

| View | Behavior |
|---|---|
| TTY | Raw PTY output |
| Visual in place | Same pane renders hook events |
| Zoom | Pane fills center; other panes become live chips |
| Mirrored | Pane stays TTY; right panel shows Visual |

- Zoom restores the split with `esc`.
- Mirrored follows focus or a pinned agent.
- Visual options include Thinking, Tool output, Inline diffs, and Timestamps.
- Density can be comfortable or compact.

TBD: does Visual input write to PTY stdin or a side channel?

### Hook rendering

Visual mode renders only from hook events.

| Event | Renders as |
|---|---|
| UserPromptSubmit | Prompt bubble with `you`, origin, and time |
| PreToolUse / PostToolUse | Tool group, edit card, or run card |
| TodoWrite | Plan checklist such as `Plan 3/5` |
| Notification · permission | Approval card |
| Stop | Final agent text and run summary |

The header can show event count, such as `events → hooks · 214`.

TBD: exact event schema per agent. TBD: adapter per agent CLI.

### Approvals

- A permission request sets state `waiting`.
- The status bar shows `▍1 agent waiting`.
- Approvals answer from pane, zoom, right panel, overview, or mobile card.
- Approval actions are `Allow`, `Always`, and `Deny`.
- TTY answers map to the CLI's own numbered prompt.
- `Always` scope is agent plus command prefix, such as `git push`.
- Mobile shows approvals from other panes as a sticky card.

TBD: where Always grants are stored. TBD: how to revoke them.

### Run panel

The full agent session panel shows:

- Status, such as `Waiting for approval`.
- Elapsed time.
- Tool-call count.
- Context usage percent.
- Files changed.
- Checkpoints with `Rewind`.
- Event stream.

TBD: checkpoint mechanism.

### Agents overview

The right-panel `Agents` tab groups agents, todos, commands, and files.

- Scope options are `Session`, `Worker`, and `All`.
- AGENTS rows show glyph, name, session, worker, state, elapsed time, activity, plan, and approval.
- TODOS group items per agent as done, now, or todo.
- COMMANDS show command, agent, result, duration, or `approve`.
- FILES TOUCHED show `A`, `M`, or `read`, path, and `+a −d`.

On mobile, the same content lives under Tools › Agents.

### Composer

- Placeholder: `Message the agent`.
- Supports `@file` mentions.
- Options can include prompts such as `Ask before push`.
- `esc` interrupts.
- Send uses the canonical composer chord.

### Images

Sources:

- Paste.
- Drag and drop.
- Mobile attach sheet: clipboard, photo library, camera, or worker file.

Upload progress reads `p2p → build-01 · 64%`.

- TTY receives an `[Image #n]` paste and shows a chip.
- Visual mode shows a composer attachment with remove `×`.

TBD: supported agents for v0.1. TBD: maximum image size and accepted formats.

### Voice

- The mic appears only when the agent supports voice input.
- Desktop toggles listening with a chord.
- Mobile uses hold to talk, release to stop, and slide up to lock.
- The transcript lands in the composer for review. It is not sent automatically.

TBD: where speech-to-text runs. TBD: how voice support is declared.

### Mobile

- Agent sessions support Visual or Terminal presentation.
- Approvals stay sticky in both presentations.
- The composer stays above the extra-key row.
- Attachments use the same sheet as other mobile file actions.
- Voice uses hold-to-talk gestures.
