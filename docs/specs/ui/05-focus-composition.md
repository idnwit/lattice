# 05 — Focus composition

Status: draft
Owns: user-facing derivation of focus context and the resulting composition of shell extension regions.

Abstract: shell extension regions follow the focused workspace context without moving focus or changing app lifecycle. Settings, empty panes, and missing panes produce no app focus context. Moving through ordinary shell chrome preserves the current context; mode matching rules are owned by [../app_sdk/10-focus-composition.md](../app_sdk/10-focus-composition.md).

## Focus context states

| Term | Meaning |
|---|---|
| Workspace focus | The pane designated for workspace interaction |
| Input focus | The control currently receiving key events |

| UI state | Focus context |
|---|---|
| A pane hosting an instance holds workspace focus | That instance and its project binding, or no project |
| An empty pane holds workspace focus | None |
| Settings is active | None |
| No tab or pane exists | None |
| Tools, worker panel, status bar, tray, or palette is used | Current workspace context is preserved |
| Active worker of the main window changes | The newly active worker's preserved context applies |
| A pane in a detached window of [14-windows.md](14-windows.md) takes focus | Current workspace context is preserved |

- FU-1: Focus context derives from workspace focus, never from hover or scroll position.
- FU-2: Activating ordinary shell chrome does not clear workspace focus context.
- FU-3: Activating settings suppresses focus context for every worker while settings remains active.
- FU-4: Leaving settings restores each worker's previous focus context when its pane still exists.
- FU-5: An empty pane produces no project context even when a project was previously focused.
- FU-16: Only the main window produces focus context, because only it shows extension regions.
- FU-6: Focus context is device-local and follows [../app_sdk/10-focus-composition.md](../app_sdk/10-focus-composition.md).

## Region behavior

| Region | Behavior when focus context changes |
|---|---|
| Workspace | Placements remain visible; only the focus treatment changes |
| Tools panel | Recomposes eligible fragments and collapses when none are visible |
| Worker panel | Recomposes eligible fragments inside platform-owned worker content |
| Status bar | Recomposes compact items around platform connection and focus context |
| Tray | Uses the active worker's context in v1 |

- FU-7: The workspace region does not re-layout when extension eligibility changes.
- FU-8: The tools panel hides or collapses when it has no visible fragments.
- FU-9: The worker panel remains visible because platform-owned worker content exists.
- FU-10: The status bar remains visible even when every app fragment is ineligible.
- FU-11: Extension regions never show app-owned empty states.
- FU-12: Region composition changes immediately because focus context is device-local.

## Examples

A focused coding-agent pane in project `A` shows worker fragments, project fragments for `A`, and fragments of that agent instance.

Moving focus to a terminal in project `B` hides project fragments for `A` and shows project fragments for `B`.

Opening settings hides every project-scoped and pane-scoped fragment while worker fragments remain eligible.

Returning from settings restores the prior composition when the prior focused pane still exists.

## Mobile behavior

- FU-13: Switching among shell regions on mobile preserves the current workspace focus context.
- FU-14: The tools region can therefore show contextual content even while the workspace region is not visible.
- FU-15: Settings remains the exception and produces no focus context while active.

## Open questions

- TBD: what exact focus restoration applies when the previously focused pane closed while settings was active?
- TBD: does the tray need additional aggregation rules to avoid rapid changes during focus movement?
- TBD: how are overflowing fragments truncated or prioritized in each region?
