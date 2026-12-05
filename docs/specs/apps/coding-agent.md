# App: coding agent

Status: draft
Owns: the design and implementation contract of the built-in coding agent app (claude-code, codex).
App SDK: [../app_sdk/](../app_sdk/). App model: [../../architecture/06-apps.md](../../architecture/06-apps.md). UX: [../ui/agent-experience.md](../ui/agent-experience.md).

## Design

A coding agent is a managed app: one `coding_agent` instance wraps one agent CLI process on a worker. Product docs treat it as an app like any other; the platform never special-cases it (06-apps.md › v1 scope rule 2).

```
viewer ── message / interrupt / approval ──▶ runner ──▶ agent process (PTY or side channel, TBD)
  ▲                                              │
  └── structured state: phase, events, todos ◀───┴── output reduced into typed state
```

| Item | Value |
|---|---|
| Id | TBD: `dev.lattice.coding-agent`? |
| Kind | `coding_agent` |
| Spawn | the agent CLI; exact argv TBD per agent |
| Views | TTY view and Visual view, independent |

1. Structured events describe prompts, tools, plans, permissions, and completion.
2. Approvals are instance-level actions with `allow`, `always`, and `deny`, valid only while the agent is `waiting`.
3. The agent's durable data comes from the agent process itself, as a pure process would (06-apps.md › Design philosophy rule 3). The platform stores no agent data.
4. A terminal shell in the same workspace stays independent: the agent is never a shell attachment.

## Details

### State

Agent instance state may expose:

| Field | Meaning |
|---|---|
| `phase` | Lifecycle phase; approvals are valid only in `waiting` |
| `events` | Structured events: user prompt, tool start, tool end, plan update, permission request, completion |
| `todos` | The agent's task list |
| `commands` | Commands the agent ran or asked to run |
| `files_touched` | Paths the agent read or wrote |
| `tool_calls` | Tool invocations |
| `context_usage` | Context window consumption |
| `elapsed` | Wall time of the run |

Completion produces an explicit terminal event.

### Actions

| Action | Validation |
|---|---|
| Message | TBD: payload, validation, errors |
| Interrupt | TBD |
| Approval (`allow` \| `always` \| `deny`) | Valid only while `waiting`; an `always` approval requires a non-empty command prefix |

### Input artifacts

1. Image transfer follows the system-model rule for agent-accepted forms.
2. Voice transcription is draft input and is never sent automatically.

### Relationship to the terminal app

| Property | Terminal shell | Coding agent |
|---|---|---|
| Process | Login shell | Agent CLI |
| State | Screen and scrollback | Structured agent state plus TTY |
| Restore | Replay of PTY output | Same mechanism: raw output replay; durable history lives in the agent's own session files |
| Finish | Shell exit ends the instance | TBD: does agent exit end the instance? |

### Open questions

- TBD: which agent CLIs are supported initially?
- TBD: what is the exact structured-event schema per agent?
- TBD: are agent events typed state, a `Log`, or another core stream?
- TBD: where are `always` approvals stored, and how are they revoked?
- TBD: does agent input write PTY stdin or use a side channel?
- TBD: what image size and format limits apply?
- TBD: how does an agent declare support for voice input?
- TBD: what is the checkpoint or rewind mechanism?
- TBD: event capture design, after M1 (06-apps.md › Coding agents)?
- TBD: which capabilities does the agent app declare (`fs` read/write for `files_touched` display? clipboard? notify?)?
- TBD: what permissions does the install flow show for a managed agent (`process_spawn`, `pty_write`)?
