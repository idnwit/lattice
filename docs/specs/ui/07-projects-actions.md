# 07 — Project, session, and tab actions

Status: draft
Owns: project and session context menus, device-local rename prompts, destructive confirmation dialogs, and action error codes.

Abstract: this child of [07-projects.md](07-projects.md) defines the context-menu actions for projects and sessions, plus the shared rename prompt and destructive confirmation dialogs also used by tab rows of [01-workspace.md](01-workspace.md). Every action follows the interaction invariant of [01-workspace.md](01-workspace.md): the deck emits the RPC and updates rows only from confirmed `/projects` or `/workspace` sync state. Exact wire schemas and error variants live in [../app_sdk/14-project-rpc.md](../app_sdk/14-project-rpc.md) and [../app_sdk/14-workspace-rpc.md](../app_sdk/14-workspace-rpc.md).

## Context menus

- PSA-1: A known project row exposes a context menu with `Rename` and destructive `Delete` last after a separator.
- PSA-2: Synthetic rows of absent project records expose no context-menu actions.
- PSA-3: A session row exposes a context menu with `Rename`, `Open in new window` of [14-windows.md](14-windows.md), and destructive `Kill session` last after a separator.
- PSA-18: A tab row exposes a context menu with `Rename`, `Open in new window`, `Close`, and destructive `Force kill` last after a separator.
- PSA-20: While a tab context menu is open, the `force_kill_tab` chord targets that tab, not the active tab.
- PSA-4: On mobile, row context-menu items open in a bottom sheet with destructive actions styled as danger rows last.

## Rename prompt

- PSA-5: `Rename` opens a device-local rename prompt prefilled with the target's current `name` or `title`.
- PSA-6: Submitting with `Enter` or the submit button sends `project.rename`, `workspace.session.rename`, or `workspace.tab.rename` without mutating local state.
- PSA-7: Pressing `Escape` or activating `Cancel` closes the rename prompt without sending an RPC.
- PSA-8: Submitting while another rename for that target is in flight is refused.
- PSA-9: Submitting with no usable worker link keeps the prompt open and shows the domain offline code from the table below.
- PSA-10: A confirmed `ok` outcome closes the rename prompt and clears its pending state, while displayed labels update only from confirmed sync state.
- PSA-11: A rejected rename RPC, malformed answer, transport failure, or connection loss keeps the prompt open with the inline stable error code below.

## Destructive confirmation

- PSA-12: `Delete`, `Kill session`, tab `Close`, and tab `Force kill` open a destructive confirmation dialog naming the target item.
- PSA-13: Confirming sends `project.remove`, `workspace.session.kill`, `workspace.tab.close`, or `workspace.tab.kill`, enters pending state, and blocks duplicate submissions.
- PSA-14: Activating `Cancel` or pressing `Escape` closes the confirmation dialog without rolling back an already sent call.
- PSA-15: Confirmed sync removal of the target item closes the confirmation dialog and clears its pending state.
- PSA-16: A rejected removal RPC, unusable link, transport failure, or connection loss keeps the confirmation dialog open with the inline stable error code below.

- PSA-19: The `Force kill` confirmation uses the copy in the table below, where `<title>` is the tab title.

| Part | Force kill copy |
|---|---|
| Title | `Force kill tab` |
| Prompt | `Force kill tab "<title>"?` |
| Detail | `Programs in this tab stop immediately and cannot save. This cannot be undone.` |
| Confirm button | `Force kill` |
| Pending status | `killing tab…` |

## Error mapping

- PSA-17: Rename prompts and destructive confirmation dialogs surface only the stable codes in the table below.

| Target | Failure | Stable code |
|---|---|---|
| Project | unusable worker link | `project.offline` |
| Project | `ProjectError::bounds_exceeded` | `project.bounds_exceeded` |
| Project | `ProjectError::duplicate_name` | `project.duplicate_name` |
| Project | `ProjectError::unknown_project` | `project.unknown_project` |
| Project | `ProjectError::has_sessions` | `project.has_sessions` |
| Project | other variant, malformed, or transport loss | `project.outcome_unknown` |
| Session | unusable worker link | `session.offline` |
| Session | `WorkspaceError::bounds_exceeded` | `session.bounds_exceeded` |
| Session | `WorkspaceError::unknown_session` | `session.unknown_session` |
| Session | other variant, malformed, or transport loss | `session.outcome_unknown` |
| Tab | unusable worker link | `tab.offline` |
| Tab | `WorkspaceError::bounds_exceeded` | `tab.bounds_exceeded` |
| Tab | `WorkspaceError::unknown_tab` | `tab.unknown_tab` |
| Tab | other variant, malformed, or transport loss | `tab.outcome_unknown` |

## Open questions

- TBD: what exact confirmation copy appears for `Delete` project, `Kill session`, and `Close` tab?
- TBD: what inline pending and error formatting is final? Interim: `failed · <code>`.
