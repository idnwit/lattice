# 12 — Projects

Status: draft
Owns: the project entity, its actions, root allowlist, persistence, and how sessions and instances bind to it.
File access inside a project: [caps/fs.md](../caps/fs.md), [architecture/14-fs.md](../architecture/14-fs.md). Ports of a project: [04-ports.md](04-ports.md). Decisions: D59, D62.

## Summary

A **project** is a named root folder on one worker.
Sessions live inside a project. File access, the file tree, and the port list are scoped to it.

## Model

```
Worker 1─* Project 1─* Session 1─* Tab 1─1 SplitTree *─ Pane
Project 1─* AppInstance (project-level, no session: the files instance)
Project 1─* detected port
Session 1─* AppInstance 0─* Process
```

## Behavior

1. A project has an id `prj`, a `name`, and a `root`: an absolute path on its worker.
2. The worker owns the `State` stream `worker/projects`. It holds one record `{prj, name, root}` per project.
3. Decks change projects only through actions on `worker/projects` (Data › Actions).
4. `create` canonicalizes `root` (symlinks resolved, no `.` or `..`). The record stores the canonical path.
5. `create` fails with `project.root_not_allowed` unless the canonical root lies under an entry of `projects.allowed_roots`.
6. `projects.allowed_roots` is a worker config key (10-settings.md › Worker config). Default: `$HOME` (proposed).
7. `create` fails with `project.root_missing` when the root is not an existing directory. TBD: may `create` make the directory?
8. `rename` changes only `name`. The root of a project never changes.
9. `remove` deletes the project record only. It never deletes, moves, or changes the root folder.
10. TBD: what happens to the sessions and instances of a removed project (closed, refused while any exist, or kept orphaned)?
11. Every session belongs to exactly one project. A session never moves to another project.
12. `create{app, package, params, session?, prj}` on `worker/apps` names the project. The worker refuses a `prj` missing from `worker/projects`, or one that differs from the session's project (architecture/06-apps.md › Instances).
12a. An instance without a session belongs to the project itself, like the `files` instance.
13. The worker stores the canonical root in the instance `meta` at `create`. It never changes for the life of the instance.
14. The bound root fills the `{project}` hole of the app's capability scopes (architecture/18-capabilities.md › Manifest).
15. A rename or a remove never changes the root bound to a live instance.
16. Guests never see absolute paths. Apps get paths relative to the project root (architecture/14-fs.md, `RelPath`).
16a. A shell created in a project starts in the project root. The `[[spawn]]` cwd default is the root, not home (amends D45).
17. `latticed` persists `worker/projects` in its data dir (D62). This is platform data, a narrow exception to "`latticed` keeps no app state on disk" (architecture/04-worker.md › Principle). TBD: file name and format?
18. TBD: may two projects have overlapping roots (one inside the other)?
19. TBD: is `name` unique per worker, and what are its length and charset?
20. The Lattice data dir and `~/.ssh` are never reachable through a project, whatever its root. A `$HOME` root does not expose them (architecture/14-fs.md › Confinement).
21. The root is opened with `O_NOFOLLOW` and checked against `projects.allowed_roots` again at every `latticed` start and every open. A root that is now a symlink, or outside the list, is refused with `project.root_not_allowed`.

## UI

1. The sessions drawer groups sessions by worker, then by project (03-sessions.md).
2. The right panel follows the project of the selected session: file tree and ports (06-files-extensions.md, 04-ports.md).
3. TBD: design canvas and simulator update (design-change.md): project rows in the sessions drawer, create, rename, remove, and the root picker.
4. TBD: key chords for create, rename, and remove (design-change.md: every action has a chord)?

## Data

### Record

| Field | Type | Example |
|---|---|---|
| `prj` | TBD: id type and width? | — |
| `name` | string | `lattice` |
| `root` | canonical absolute path | `/home/ada/src/lattice` |

### Actions on `worker/projects`

| Action | Result | Errors |
|---|---|---|
| `create{name, root}` | `prj` | `project.root_not_allowed`, `project.root_missing` |
| `rename{prj, name}` | — | `project.unknown` |
| `remove{prj}` | — | `project.unknown` |

All codes are proposed.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. `create` never stores a root outside `projects.allowed_roots`. Check: proptest `a_project_root_is_always_allowed`.
2. `remove` never changes the root folder. Check: test `removing_a_project_keeps_its_folder`.
3. The data dir and `~/.ssh` are never reachable. Check: test `the_data_dir_is_never_reachable`.
4. A root swapped for a symlink is refused at the next open. Check: test `a_root_swapped_for_a_symlink_is_refused`.
5. `create` with a `prj` that is unknown or differs from the session's is refused. Check: test `create_with_a_foreign_prj_is_refused`.

## Open questions

- TBD: does a worker get a default project (for example `$HOME`) at pairing, so a new session needs no create first?
- TBD: are projects listed per worker only, or also in the user `Doc` with the session list (02-connectivity.md › Device sync)?
