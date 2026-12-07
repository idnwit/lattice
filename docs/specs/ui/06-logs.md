# 06 — Logs

Status: draft
Owns: log viewer screens, CLI interaction, filtering, copy behavior, and log-related UX states.

Abstract: this file covers how the user inspects node-local logs on desktop, mobile, and CLI. Most viewing UX is still TBD.

Logs are node-local operational data rendered through a viewer.

```mermaid
flowchart LR
    logs["worker/proc log files"] --> filters["viewer filters"] --> inspect["user inspection"]
```

| Principle | Contract |
|---|---|
| Operational | Logs are not synchronized app state |
| Inspectable | User can filter, follow, copy, and understand source |
| Privacy-aware | Copying and display respect redaction rules |
| Mobile | Same source/filter model in a simplified viewer |

## Concept

Each node writes rotating logs under its data dir.

- Sources are `app`, `worker`, and `proc`.
- The deck can show logs through viewer apps.
- The exact viewing UX is not yet specified.

## Desktop viewer

TBD: what are the entry points and the navigation?
TBD: what is the layout for the source, level, time, module, and message columns?
TBD: how do filtering and search behave?
TBD: how do live-tail and pause behave?
TBD: what are the empty, missing-file, rotation, and read-error states?
TBD: does Copy redact node ids?

## Mobile viewer

TBD: what is the entry point?
TBD: is the layout a list or a detail view?
TBD: which filter controls exist?
TBD: how do copy and share behave?
TBD: what are the touch targets and the row density?

## CLI

TBD: what are the `lattice logs` command and its flags?
TBD: what is the default output format?
TBD: which source, level, tail, follow, and file-selection options exist?
TBD: what is the exact error copy for missing logs?

## Copy and privacy

Log copy must not expose pairing secrets, session keys, content keys, or payload bytes.
TBD: are copied node ids redacted?
TBD: does export include rotated files?

## Relationship to other files

- Settings may expose log-related app settings through [05-settings.md](05-settings.md).
- Workspace panes can host log viewers through [02-workspace.md](02-workspace.md).
- Chords for log viewer actions belong in [07-keyboard.md](07-keyboard.md) once defined.
