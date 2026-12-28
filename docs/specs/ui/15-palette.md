# 15 — Command palette

Status: draft
Owns: the command palette surface — one overlay for navigation and actions, opened by its chrome chord.

Abstract: the command palette is system chrome: one overlay surface opened by its chord, which lives in [02-input.md](02-input.md). It carries platform entries only in v1. Composition and ranking are undecided.

## Rules

- CP-1: Results may group navigation entries and actions in sections.
- CP-2: The selected row uses the standard selected treatment; no other row does.
- CP-3: The palette contains platform entries only in v1.

## Open questions

- TBD: which sources feed the command palette, how are results ranked, and which sections exist?
