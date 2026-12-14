# 07 — Projects and sessions tree

Status: draft
Owns: the project and session tree in the worker panel — its content, order, creation entries, dialogs, and selection behavior.

Abstract: the worker panel carries one tree of projects with their sessions per worker. The user creates a project first, then sessions inside it. Project records, their order representation, and session membership are worker-owned per [../app_sdk/14-project.md](../app_sdk/14-project.md) and [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md); this spec owns only the user-facing tree and never restates those representations. The interaction invariant of [01-workspace.md](01-workspace.md) applies to every creation here.

## Tree

```text
PROJECTS                    + Project
▾ <project name>            <folder>
    <session title>
    + Session
▾ <project name>            <folder>
    + Session
```

- PS-1: The worker panel of each worker shows that worker's projects, each with its sessions nested beneath it.
- PS-2: Projects display in creation order per the ordering rule of [../app_sdk/14-project.md](../app_sdk/14-project.md).
- PS-3: Sessions display in the order of [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md).
- PS-4: A project row shows its display name.
- PS-5: A session row shows its title.
- PS-6: A worker with no stored project records shows no projects, because pairing never creates one.
- PS-7: Once the confirmed `/projects` replica is empty, the tree is an empty state of [03-feedback.md](03-feedback.md) whose one recovery action is `+ Project`.
- TBD: what is the empty-tree copy?

## Create project

- PS-8: `+ Project` in the tree opens a centered dialog with exactly two fields: a name field and a folder-on-worker field.
- PS-9: The dialog names the worker the project is created on.
- PS-10: Submitting sends the project create action of [../app_sdk/14-project.md](../app_sdk/14-project.md).
- PS-11: The new project row appears only when the confirmed state reaches the deck.
- PS-12: The dialog follows the validation and failure semantics of the project create action; their presentation is undecided.
- TBD: what is the exact dialog copy, including title, field labels, and submit label?
- TBD: does the folder field offer path completion or existence feedback?
- TBD: how are validation errors of project creation presented?

## Create session

- PS-13: `+ Session` sits beneath its project and creates the session inside that project.
- PS-14: The creation follows the session create action of [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md).
- PS-15: The new session row appears only when the confirmed state reaches the deck.
- TBD: is session creation immediate, or does it carry a dialog?
- TBD: what names a new session, and what is its initial title?

## Selection

- PS-16: Selecting a session makes it the active workspace content of that worker.
- PS-17: A selected session shows where to create apps: its tabs, panes, and the creation entries of [08-app-picker.md](08-app-picker.md).
- PS-18: Selection is device-local chrome per [00-frame.md](00-frame.md).
- PS-19: A session whose project is absent from the confirmed `/projects` replica groups under a synthetic project row carrying that project id, ordered after known projects.

## Open questions

- TBD: what does selecting a project row do, if anything?
- TBD: what do session rows show beyond the title — activity, attention, or counts?
- TBD: can the user collapse a project in the tree, and is that state device-local?
- TBD: when a multi-tab session is selected, does its device-local active tab restore or does its first tab activate?
