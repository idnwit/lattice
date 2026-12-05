# Logs

Status: draft
Owns: the boundary between node logs and operations specs.
Composes `../core/00-system-model.md`, `../core/01-connectivity.md`, and `../core/02-sync-protocol.md`; it must not redefine their semantics.

## Design

Node log files are an operational contract owned by `../core/00-system-model.md`.
This operations spec defines no extra runtime behavior.

## Details

Log sources, file location, line format, rotation, retention, redaction, and failure behavior stay in `../core/00-system-model.md`.
This spec adds no stream, action, schema, or UI contract.

TBD: Will future node roles require additional log sources?
