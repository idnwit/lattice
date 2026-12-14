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
- PS-20: An unconfirmed `/projects` replica shows neither project rows nor the PS-7 empty state.
- PS-21: The PROJECTS section sits above the worker panel's extension fragments.
- TBD: what is the empty-tree copy?
- TBD: what label does a synthetic project row show? Interim: its opaque project id.

## Create project

- PS-8: `+ Project` in the tree opens a centered dialog with exactly two fields: a name field and a folder-on-worker field.
- PS-9: The dialog names the worker the project is created on.
- PS-10: Submitting sends the project create action of [../app_sdk/14-project.md](../app_sdk/14-project.md).
- PS-11: The new project row appears only when the confirmed state reaches the deck.
- PS-12: The dialog follows the validation and failure semantics of the project create action; their presentation is undecided.
- PS-22: Opening the dialog without an active worker is refused.
- PS-23: An open dialog stays bound to the worker it named when it opened.
- PS-24: A submission with no usable worker link is refused with the stable code `project.offline`.
- PS-25: The first routed submission for a worker clears that dialog's prior error and shows the waiting state.
- PS-26: A second submission for the same worker while its create is in flight is refused.
- PS-27: Closing the dialog keeps its worker's in-flight create, and reopening that worker's dialog clears its error while keeping the waiting state.
- PS-28: A `project.create` rejection for a worker keeps that worker's open dialog with the stable code of the table below.
- PS-29: A malformed answer, transport failure, or closed call receiver keeps that worker's open dialog with `project.outcome_unknown`.
- PS-30: A connection rebuild, a closed connection, or a core status making the link unusable fails that worker's in-flight create with `project.outcome_unknown`.
- PS-31: A confirmed `ok` outcome closes that worker's dialog and clears its waiting state.
- PS-32: An error reported after that worker's dialog closed is dropped.
- PS-33: `+ Project` while a dialog is already open keeps that dialog's worker binding and state.
- PS-34: In-flight creates belong to their worker and are independent of creates on other workers.
- PS-35: A dialog shows waiting or error state only from its own worker, and another worker's outcomes never close or change it.
- PS-36: Opening the dialog after closing on another worker binds it to the active worker and shows that worker's own state.

| `ProjectError` variant | Stable code |
|---|---|
| `invalid_folder` | `project.invalid_folder` |
| `folder_denied` | `project.folder_denied` |
| `bounds_exceeded` | `project.bounds_exceeded` |
| `duplicate_name` | `project.duplicate_name` |

- TBD: what is the exact dialog copy, including title, field labels, and submit label?
- TBD: does the folder field offer path completion or existence feedback?
- TBD: how are validation errors of project creation presented?
- TBD: how does the dialog report fields over the project-create bounds before submission? Interim: inline `failed · project.bounds_exceeded` and a disabled Create with an inline reason.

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
- TBD: is there a chrome chord for opening the `+ Project` dialog?
