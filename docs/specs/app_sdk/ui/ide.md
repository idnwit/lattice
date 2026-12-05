# IDE

Status: draft
Owns: the viewer-facing capability for opening a project path in an IDE on the viewing deck.
Capability id: `dev.lattice.deck.ide`, version 1. Side: viewer.

## Design

IDE capability opens a project-relative path in a local desktop IDE.

```text
viewer ── open(RelPath) ─▶ deck host
                             ├─ ensure SSH grant prompt
                             ├─ choose IDE
                             └─ open IDE URI or offer handoff
```

1. The effect is local to the viewing deck.
2. The path is relative to the calling instance's project root.
3. The host owns SSH grant prompting, IDE selection, and URI construction.
4. The app never receives SSH credentials or worker connection details.
5. Mobile decks may offer handoff to a desktop deck.
6. IDE access implies terminal-equivalent power and requires explicit user approval.

## Details

### Permission

```toml
[caps."dev.lattice.deck.ide"]
version = 1
```

1. Declaring the capability lets the app request IDE opening.
2. It does not itself grant SSH access.
3. The deck host must prompt before creating the SSH grant.
4. A user denial prevents the IDE open.
5. An SSH grant identifies one worker and one deck device.
6. TBD: Can the grant also narrow to one project?

### Method

| Method | Effect |
|---|---|
| `open(path: RelPath)` | Open `path` of the principal's project in an IDE on this deck |

1. `path` follows the project `RelPath` rules in [../core/projects.md](../core/projects.md).
2. The empty path opens the project root.
3. Absolute paths are impossible in the API.
4. The host may resolve the path for the IDE but must preserve project confinement.
5. Calls are fire and forget.
6. TBD: Does opening a file support line and column positions?

### Host-owned flow

```text
open(path)
   │
   ├─ no SSH grant ─▶ prompt user ─▶ denied: no open
   │                         │
   │                         └─ approved: create grant
   ├─ choose IDE target
   ├─ desktop capable ─▶ open IDE URI
   └─ mobile or incapable ─▶ offer desktop handoff
```

1. Supported IDE targets are VS Code, Cursor, Zed, and JetBrains Gateway.
2. The host chooses among installed and configured IDEs.
3. TBD: Can an app request a specific IDE?
4. TBD: How is the default IDE chosen and changed?
5. TBD: What exact handoff transport and payload are used?

### Security boundary

| Exposed to app | Not exposed to app |
|---|---|
| `RelPath` input | SSH private keys |
| Fire-and-forget failure | Worker host details |
| Project-relative opening | Raw tunnel or socket control |
| Host error state | Arbitrary shell execution |

1. IDE access is terminal-equivalent power.
2. Removing the paired device revokes access according to the core trust model.
3. A paired deck already has broad worker control; the grant primarily guards app-initiated access.
4. Apps must not treat IDE opening as a lightweight preview action.
5. TBD: How are revoked or expired grants represented to the app?

### Failure behavior

| Failure | Meaning |
|---|---|
| User denies prompt | No SSH grant and no IDE open |
| No supported IDE | Host shows or returns unsupported state |
| Mobile without handoff target | Host offers no completion |
| Worker offline | Open cannot complete |
| Invalid path | Capability validation failure |

1. Exact error codes are TBD.
2. A failure does not mutate project files or worker state.
3. TBD: Are failures delivered through tagged capability errors only?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Explicit “Open in IDE” button | Silent background SSH setup |
| Open selected project file | Arbitrary local file opening |
| Open project root | Remote shell execution |

### Invariants

1. `open` never creates SSH access without the user's prompt answer.
2. The app receives no SSH credential or raw tunnel authority.
3. Paths remain project-relative in the app-facing API.
4. Mobile handoff never silently grants another device access.
5. IDE opening does not mutate worker state except required access-grant state approved by the user.

### Open questions

- TBD: What are exact error codes and result events?
- TBD: What is the SSH grant schema and revocation flow?
- TBD: Can a user choose the IDE per project or per app?
- TBD: How are line and column positions encoded?
- TBD: Does opening a directory differ from opening a file?
- TBD: What confirmation is required before desktop handoff?
