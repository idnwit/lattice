# 03 — Agents

Status: draft
Owns: agent lifecycle UX, views, hook rendering, approvals, run panel, overview, and media input presentation.

Abstract: agent UX is the deck-side presentation of one worker-side coding-agent CLI process. State-machine semantics live in [../apps/02-coding-agent.md](../apps/02-coding-agent.md); this file owns how states render. Canonical chords live in [07-keyboard.md](07-keyboard.md).

```mermaid
flowchart TB
    proc["agent process on worker"] --- tty["TTY view"]
    proc --- visual["Visual in place"]
    proc --- zoom["Zoom"]
    proc --- mirrored["Mirrored visual panel"]
```

| Principle | Contract |
|---|---|
| App instance | Agent UX exists only for managed `coding_agent` instances |
| Shared cursor | Views of one instance share one event cursor |
| Approval | `waiting` is visible everywhere approval can be answered |
| Input artifacts | Images and voice drafts require explicit review/send |
| Mobile | Approvals stay sticky; composer remains reachable |

## Concept

- An agent is a `coding_agent` app instance on a worker; its CLI runs in a PTY.
- Agents open only from deck UI. Running the CLI in a shell gives no agent UX.
- Agents render five states: `working`, `waiting`, `idle`, `done`, and `error`.
- Completion raises a toast offering `Review`: ``Agent `refactor-auth` finished on build-01 · 12 files``.

## Lifecycle

- `+ Agent` or the `+` menu starts an agent in a new pane; the deck sends `create` for the agent app.
- v1 has no params form; the agent starts in the session cwd. The PTY keeps running while views change, and all views share one event cursor.

TBD: what is the params form for env, model, and first prompt?

## Views

| View | Behavior |
|---|---|
| TTY | Raw PTY output |
| Visual in place | Same pane renders hook events |
| Zoom | Pane fills center; other panes become live chips |
| Mirrored | Pane stays TTY; right panel shows Visual |

- Zoom restores the split with `esc`. Mirrored follows focus or a pinned agent.
- Visual options: Thinking, Tool output, Inline diffs, Timestamps. Density is comfortable or compact.

TBD: does Visual input write to PTY stdin or a side channel?

## Hook rendering

Visual mode renders only from hook events. The header can show event count, such as `events → hooks · 214`.

| Event | Renders as |
|---|---|
| UserPromptSubmit | Prompt bubble with `you`, origin, and time |
| PreToolUse / PostToolUse | Tool group, edit card, or run card |
| TodoWrite | Plan checklist such as `Plan 3/5` |
| Notification · permission | Approval card |
| Stop | Final agent text and run summary |

TBD: what is the exact event schema per agent? TBD: is there one adapter per agent CLI?

## Approvals

- A permission request sets state `waiting`; the status bar shows `▍1 agent waiting`.
- Approvals answer from pane, zoom, right panel, overview, or mobile card. Actions are `Allow`, `Always`, and `Deny`.
- TTY answers map to the CLI's own numbered prompt. `Always` scope is agent plus command prefix, such as `git push`.
- Mobile shows approvals from other panes as a sticky card.

TBD: where are Always grants stored? TBD: how are they revoked?

## Run panel

The full agent session panel shows:

- Status, such as `Waiting for approval`, plus elapsed time, tool-call count, and context usage percent.
- Files changed, checkpoints with `Rewind`, and the event stream.

TBD: what is the checkpoint mechanism?

## Agents overview

The right-panel `Agents` tab groups agents, todos, commands, and files. Scope options are `Session`, `Worker`, and `All`. On mobile, the same content lives under Tools › Agents.

- AGENTS rows show glyph, name, session, worker, state, elapsed time, activity, plan, and approval.
- TODOS group items per agent as done, now, or todo.
- COMMANDS show command, agent, result, duration, or `approve`.
- FILES TOUCHED show `A`, `M`, or `read`, path, and `+a −d`.

## Composer

- Placeholder: `Message the agent`. Supports `@file` mentions. Options can include prompts such as `Ask before push`.
- `esc` interrupts. Send uses the canonical composer chord.

## Images

Sources: paste, drag and drop, and the mobile attach sheet (clipboard, photo library, camera, or worker file). Upload progress reads `p2p → build-01 · 64%`.

- TTY receives an `[Image #n]` paste and shows a chip. Visual mode shows a composer attachment with remove `×`.

TBD: which agents are supported in v0.1? TBD: what are the maximum image size and the accepted formats?

## Voice

- The mic appears only when the agent supports voice input. Desktop toggles listening with a chord.
- Mobile uses hold to talk, release to stop, and slide up to lock. The transcript lands in the composer for review; it is not sent automatically.

TBD: where does speech-to-text run? TBD: how is voice support declared?

## Mobile

- Agent sessions support Visual or Terminal presentation. Approvals stay sticky in both.
- The composer stays above the extra-key row. Attachments use the same sheet as other mobile file actions.
