# 08 — App picker (R6)

Status: draft
Owns: the R6 content and creation behavior of the app picker — what it offers, and what choosing an entry does.

Abstract: the app picker is the surface through which the user opens app content in a pane or tab, reached through the creation entries of [01-workspace.md](01-workspace.md). In R6 it offers at most the test-only sample app, and choosing an entry always creates a new instance. This spec owns only the user-facing contract; instance modes, creation intents, and attachment semantics belong to [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) and [../app_sdk/00-instance-rpc.md](../app_sdk/00-instance-rpc.md) and are never restated here.

## Content

- AP-1: The picker lists pane-mode apps available on the active worker.
- AP-2: In the local Docker test setup the picker offers the test-only sample app.
- AP-3: Outside that setup the picker may hold no entries at all.
- AP-4: A picker with no entries is an empty state of [03-feedback.md](03-feedback.md).
- TBD: what is the empty-picker copy?

## Creation behavior

- AP-5: In R6, choosing an entry always creates a new instance of that app.
- AP-6: R6 offers no attach-to-existing choice; attaching to running instances is a later-slice feature.
- AP-7: Creation is create-then-attach: the deck requests instance creation first, and the pane attaches only once the instance exists per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).
- AP-12: A picker entry targeting an existing tab skips tab creation; one targeting a new tab creates the instance, then the tab, then the placement, waiting for each confirmed state before the next request.
- AP-8: The placement appears only when confirmed, per the interaction invariant of [01-workspace.md](01-workspace.md).
- AP-9: A failed creation keeps its stable platform error class available to the picker surface, and exact failure presentation is undecided.
- AP-10: An instance created in a session binds that session's project per [../app_sdk/14-project.md](../app_sdk/14-project.md).
- AP-11: When attachment of a successfully created instance fails, the deck closes that instance and presents the attachment failure on the picker surface.

## Open questions

- TBD: what does one picker entry show — name, description, mode, or icon?
- TBD: does the R6 picker have a search field, or only a list?
- TBD: what is the picker title and copy when opened in a pane versus in a tab?
- TBD: what is the exact presentation and copy of platform-action failure in the picker?
- TBD: how does the post-R6 picker distinguish creating a new instance from attaching to an existing one?
- TBD: how does the deck correlate a creation call whose response is lost per WSR-19 to WSR-21 of [../app_sdk/14-workspace-rpc.md](../app_sdk/14-workspace-rpc.md)?
- TBD: does AP-11 auto-close the instance when attachment fails with an unknown outcome instead of a typed rejection?
- TBD: when `workspace.tab.create` is rejected after instance creation, does the deck close the created instance?
- TBD: how long does the deck wait for a confirmed instance record, tab, or placement before failing the creation?
- TBD: how many creation sequences may be active or retained, and what happens to active sequences on rebind?
