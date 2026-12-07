# App: coding agent

Status: draft
Owns: the design and implementation contract of the built-in coding agent app (claude-code, codex), including the agent state machine (`working`, `waiting`, `idle`, `done`, `error`).

Abstract: one `coding_agent` instance wraps one agent CLI process on a worker and reduces its output into structured typed state. Process behavior follows [../app_sdk/03-process.md](../app_sdk/03-process.md); state syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md) and intent travels as rpc per [../core/03-rpc.md](../core/03-rpc.md). User interaction follows the generic mechanisms of the ui layer.

The platform treats the agent as an app like any other and never special-cases it.

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc: message / interrupt / approval" --> runner["runner"]
    runner --> proc["agent process (PTY or side channel, TBD)"]
    proc -- "output reduced into typed state" --> state["structured state: phase, events, todos"]
    state --> viewer
```

| Item | Value |
|---|---|
| Id | TBD: `dev.lattice.coding-agent`? |
| Kind | `coding_agent` |
| Instance mode | `pane` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Spawn | the agent CLI through a template of [../app_sdk/03-process.md](../app_sdk/03-process.md); exact argv TBD per agent |
| Views | TTY view and Visual view, independent |

1. Structured events describe prompts, tools, plans, permissions, and completion.
2. Visual agent state derives from structured events, never from screen parsing.
3. Approvals are instance-level actions with `allow`, `always`, and `deny`, valid only while the agent is `waiting`.
4. The agent's durable data comes from the agent process itself, and the platform stores no agent data.
5. A terminal shell in the same project stays independent: the agent is never a shell attachment.

## Agent states

This spec is the single owner of agent state semantics; every surface presenting them references this spec.

| State | Meaning |
|---|---|
| `working` | The agent is actively processing a run |
| `waiting` | The agent blocks on a user approval |
| `idle` | The agent has no active run |
| `done` | The run completed |
| `error` | The run failed |

1. A permission request sets the state to `waiting`.
2. Completion produces an explicit terminal event and sets the state to `done`.
3. TBD: what are the exact transitions and triggers of `idle` and `error`?

## State

Agent instance state may expose:

| Field | Meaning |
|---|---|
| `phase` | Lifecycle state above; approvals are valid only in `waiting` |
| `events` | Structured events: user prompt, tool start, tool end, plan update, permission request, completion |
| `todos` | The agent's task list |
| `commands` | Commands the agent ran or asked to run |
| `files_touched` | Paths the agent read or wrote |
| `tool_calls` | Tool invocations |
| `context_usage` | Context window consumption |
| `elapsed` | Wall time of the run |

## Actions

| Action | Validation |
|---|---|
| Message | TBD: what are the payload, validation, and errors? |
| Interrupt | TBD |
| Approval (`allow` \| `always` \| `deny`) | Valid only while `waiting`; an `always` approval requires a non-empty command prefix |

## Input artifacts

1. Image transfer follows the system-model rule for agent-accepted forms.
2. Voice transcription is draft input and is never sent automatically.

## Relationship to the terminal app

| Property | Terminal shell | Coding agent |
|---|---|---|
| Process | Login shell | Agent CLI |
| State | Visible screen | Structured agent state plus TTY |
| Durable history | Private paged scrollback | The agent's own session files |
| Finish | Shell exit ends the instance | TBD: does agent exit end the instance? |

## Open questions

- TBD: which agent CLIs are supported initially?
- TBD: what is the exact structured-event schema per agent?
- TBD: where are `always` approvals stored, and how are they revoked?
- TBD: does agent input write PTY stdin or use a side channel?
- TBD: what image size and format limits apply?
- TBD: how does an agent declare support for voice input?
- TBD: what is the checkpoint or rewind mechanism?
- TBD: which app_sdk contracts does the agent app use, such as [../app_sdk/04-fs.md](../app_sdk/04-fs.md) for `files_touched` display or [../app_sdk/08-effects.md](../app_sdk/08-effects.md) for clipboard and notification effects?
