# IDE

Status: draft
Owns: the viewer-facing contract for opening a project path in an IDE on the viewing deck.

Abstract: a viewer asks its deck host to open a project-relative path in a local desktop IDE. The host owns access-grant prompting, IDE selection, and URI construction. The app never receives credentials or worker connection details.

```mermaid
flowchart LR
    viewer["viewer"] -- "open(RelPath)" --> host["deck host"]
    host --> grant["ensure SSH grant prompt"]
    host --> choose["choose IDE"]
    host --> open["open IDE URI or offer handoff"]
```

- ID-1: The effect is local to the viewing deck.
- ID-2: The path is relative to the calling instance's project root per [04-fs.md](04-fs.md).
- ID-3: The host owns SSH grant prompting, IDE selection, and URI construction.
- ID-4: The app never receives SSH credentials or worker connection details.
- ID-5: IDE access implies terminal-equivalent power and requires explicit user approval.
- ID-6: v1 serves built-in trusted apps only, so no install-time permission machinery exists; the user prompt is the gate.
- ID-7: TBD: what mechanism carries the open call from viewer WASM to the deck host?

## Method

| Method | Effect |
|---|---|
| `open(path: RelPath)` | Open `path` of the instance's project in an IDE on this deck |

- ID-8: `path` follows the project `RelPath` rules of [04-fs.md](04-fs.md), and the empty path opens the project root.
- ID-9: Absolute paths are impossible in the API, and the host must preserve project confinement when resolving.
- ID-10: Calls are fire and forget.
- ID-11: TBD: does opening a file support line and column positions?

## Host-owned flow

```mermaid
flowchart LR
    open["open(path)"] --> nogr["no SSH grant"] --> prompt["prompt user"]
    prompt --> denied["denied: no open"]
    prompt --> approved["approved: create grant"]
    open --> capable["desktop capable"] --> uri["open IDE URI"]
    open --> mobile["mobile or incapable"] --> handoff["offer desktop handoff"]
```

- ID-12: Supported IDE targets are VS Code, Cursor, Zed, and JetBrains Gateway, and the host chooses among installed ones.
- ID-13: A user denial prevents the IDE open; an SSH grant identifies one worker and one deck device.
- ID-14: Mobile decks may offer handoff to a desktop deck, never silently granting another device access.
- ID-15: TBD: how is the default IDE chosen, and can an app request a specific IDE?
- ID-16: TBD: what exact handoff transport and payload are used?

## Security boundary

| Exposed to app | Not exposed to app |
|---|---|
| `RelPath` input | SSH private keys |
| Fire-and-forget failure | Worker host details |
| Host error state | Raw tunnel or socket control |

- ID-17: Removing the paired device revokes access according to the core trust model.
- ID-18: TBD: how are revoked or expired grants represented to the app?

## Failure behavior

| Failure | Meaning |
|---|---|
| User denies prompt | No SSH grant and no IDE open |
| No supported IDE | Host shows unsupported state |
| Mobile without handoff target | Host offers no completion |
| Worker offline per [../core/01-connectivity.md](../core/01-connectivity.md) | Open cannot complete |
| Invalid path | Validation failure |

- ID-19: A failure never mutates project files or worker state.
- ID-20: TBD: what are the exact error codes and their delivery mechanism?

## Invariants

- ID-21: `open` never creates SSH access without the user's prompt answer.
- ID-22: The app receives no SSH credential or raw tunnel authority.
- ID-23: Paths remain project-relative in the app-facing API.
- ID-24: IDE opening mutates no worker state beyond access-grant state the user approved.

## Open questions

- TBD: what is the SSH grant schema and revocation flow, and can a grant narrow to one project?
- TBD: does opening a directory differ from opening a file?
- TBD: what confirmation is required before desktop handoff?
