# 06 — Logs

Status: draft
Owns: log viewer screens, CLI interaction, filtering, copy behavior, and log-related UX states.

## Design

Logs are node-local operational data rendered through a viewer.

```text
worker/proc log files ─▶ viewer filters ─▶ user inspection
```

| Principle | Contract |
|---|---|
| Operational | Logs are not synchronized app state |
| Inspectable | User can filter, follow, copy, and understand source |
| Privacy-aware | Copying and display respect redaction rules |
| Mobile | Same source/filter model in a simplified viewer |

## Details

### Concept

Each node writes rotating logs under its data dir. Sources are `app`, `worker`, and `proc`.
The deck can show logs through viewer apps. The exact viewing UX is not yet specified.

### Desktop viewer

TBD: entry points and navigation.
TBD: layout for source, level, time, module, and message columns.
TBD: filtering and search behavior.
TBD: live-tail and pause behavior.
TBD: empty, missing-file, rotation, and read-error states.
TBD: whether Copy redacts node ids.

### Mobile viewer

TBD: entry point.
TBD: list vs detail layout.
TBD: filter controls.
TBD: copy and share behavior.
TBD: touch targets and row density.

### CLI

TBD: `lattice logs` command and flags.
TBD: default output format.
TBD: source, level, tail, follow, and file-selection options.
TBD: exact error copy for missing logs.

### Copy and privacy

Log copy must not expose pairing secrets, session keys, content keys, or payload bytes.
TBD: whether copied node ids are redacted.
TBD: whether export includes rotated files.

### Relationship to other files

- Settings may expose log-related app settings through [settings.md](settings.md).
- Workspace panes can host log viewers through [workspace.md](workspace.md).
- Chords for log viewer actions belong in [keyboard.md](keyboard.md) once defined.
