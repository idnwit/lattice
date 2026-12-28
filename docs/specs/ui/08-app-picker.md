# 08 — App picker (R6)

Status: draft
Owns: the R6 content, triggers, and creation behavior of the app picker — what it offers, and what choosing an entry does.

Abstract: the app picker is the surface through which the user opens app content in a pane or tab, reached through the creation entries of [01-workspace.md](01-workspace.md). Entries are host-supplied pane-mode apps from the deck's built-in packages; the shipping deck supplies the built-in terminal app, and the local Docker test setup build additionally supplies the test-only sample app. Choosing an entry always creates a new instance. This spec owns only the user-facing contract; instance modes, creation intents, and attachment semantics belong to [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) and [../app_sdk/00-instance-rpc.md](../app_sdk/00-instance-rpc.md) and are never restated here.

## Content

- AP-1: The picker lists host-supplied pane-mode apps from the deck's built-in packages.
- AP-2: The default shipping deck supplies one entry for `dev.lattice.terminal` and embeds its package for worker provisioning.
- AP-3: The local Docker test setup build (`test-apps`) additionally supplies one entry for `dev.lattice.sample` and embeds its package for worker provisioning.
- AP-4: A picker with no entries is an empty state of [03-feedback.md](03-feedback.md).
- AP-13: Entries keep the host-supplied order.
- TBD: what does one picker entry show — name, description, mode, or icon?

## Target and triggers

- AP-14: `+` in the tab bar of [01-workspace.md](01-workspace.md) opens the picker targeting a new tab in the selected session.
- AP-15: The WS-9 empty-tab action opens the picker targeting that existing tab.
- AP-32: The WS-53 empty-session action opens the picker targeting a new tab in that session.
- AP-16: The picker validates its target against the confirmed workspace of the active worker.
- AP-17: The picker binds to the active worker when it opens and stays bound until it closes.
- AP-18: Opening the picker without an active worker or a confirmed target is refused and shows nothing.
- AP-19: The picker is device-local and never mutates shared state optimistically.
- AP-20: The picker closes on Escape, its close action, or a confirmed creation.
- AP-21: Closing the picker does not cancel an in-flight creation.
- AP-22: Reopening a worker's picker while its creation is in flight shows the pending state and clears any prior error.
- AP-23: Reopening after a settled outcome shows no pending state and no prior error.
- TBD: what is the picker title and copy when opened in a pane versus in a tab?
- TBD: does the R6 picker have a search field, or only a list?

## Creation behavior

- AP-5: In R6, choosing an entry always creates a new instance of that app.
- AP-6: R6 offers no attach-to-existing choice; attaching to running instances is a later-slice feature.
- AP-7: Creation is create-then-attach: the deck requests instance creation first, and the pane attaches only once the instance exists per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).
- AP-12: A picker entry targeting an existing tab skips tab creation; one targeting a new tab creates the instance, then the tab, then the placement, waiting for each confirmed state before the next request.
- AP-8: The placement appears only when confirmed, per the interaction invariant of [01-workspace.md](01-workspace.md).
- AP-9: A failed creation keeps its stable platform error class available to the picker surface, and exact failure presentation is undecided.
- AP-10: An instance created in a session binds that session's project per [../app_sdk/14-project.md](../app_sdk/14-project.md).
- AP-11: When attachment of a successfully created instance fails, the deck closes that instance and presents the attachment failure on the picker surface.
- AP-24: Choosing an entry validates the entry and confirmed target; a missing target records `app.no_session` or `app.no_tab` without starting a creation.
- AP-25: Choosing an accepted entry marks the picker pending, disables entries, and refuses duplicate submissions until the creation settles.
- AP-26: A submission with no usable worker link is refused with `app.offline` without starting a creation.
- AP-27: A failed creation keeps the picker open with the stable code of the table below and clears pending.
- AP-28: A confirmed creation closes the picker and clears pending.
- AP-29: A connection rebuild, closed connection, or unusable core link fails an active picker creation as `app.outcome_unknown` and clears pending, except that a compensating typed attachment failure keeps its typed code per AP-11.
- AP-30: Terminal creation records are forgotten after observation so the retained creation table stays bounded.
- AP-31: The picker exposes exactly the stable codes of the table below.
- AP-33: A confirmed picker creation makes the created tab the active tab of its session, in the window that opened the picker, as device-local selection when that tab exists in confirmed `/workspace`.
- AP-34: A picker-created tab gets a random title of an adjective and an animal, such as `Brave Otter`.
- AP-35: The title differs from every tab title of the same session while an unused pair is left.

| Failure | Stable code |
|---|---|
| unusable worker link | `app.offline` |
| new-tab target session absent | `app.no_session` |
| existing-tab target tab absent | `app.no_tab` |
| active-create bound reached | `app.create_busy` |
| local request validation | `app.invalid_request` |
| `InstanceError::unknown_app` | `app.unknown_app` |
| `InstanceError::unknown_instance`, `WorkspaceError::unknown_instance` | `app.unknown_instance` |
| `InstanceError::not_pane_mode` | `app.not_pane_mode` |
| `InstanceError::limit_reached` | `app.limit_reached` |
| `InstanceError::unknown_project`, `WorkspaceError::unknown_project` | `app.unknown_project` |
| `WorkspaceError::unknown_session` | `app.unknown_session` |
| `WorkspaceError::unknown_tab` | `app.unknown_tab` |
| `WorkspaceError::unknown_placement` | `app.unknown_placement` |
| `WorkspaceError::instance_closing` | `app.instance_closing` |
| `WorkspaceError::incompatible_surface` | `app.incompatible_surface` |
| `WorkspaceError::duplicate_attachment` | `app.duplicate_attachment` |
| `WorkspaceError::bounds_exceeded` | `app.bounds_exceeded` |
| `WorkspaceError::project_mismatch` | `app.project_mismatch` |
| unknown transport, malformed, or loss outcome | `app.outcome_unknown` |

## Open questions

- TBD: what is the exact presentation and copy of platform-action failure in the picker? Interim: inline `failed · <code>`.
- TBD: what are the empty-state, pending, and hint copy strings? Interim: `No apps available`, `This deck has no pane apps to open`, `opening app…`, `Enter opens · Esc closes`.
- TBD: how does the post-R6 picker distinguish creating a new instance from attaching to an existing one?
- TBD: how does the deck correlate a creation call whose response is lost per WSR-19 to WSR-21 of [../app_sdk/14-workspace-rpc.md](../app_sdk/14-workspace-rpc.md)?
- TBD: does AP-11 auto-close the instance when attachment fails with an unknown outcome instead of a typed rejection?
- TBD: when `workspace.tab.create` is rejected after instance creation, does the deck close the created instance?
- TBD: how long does the deck wait for a confirmed instance record, tab, or placement before failing the creation?
- TBD: how many creation sequences may be active or retained?
