# Spec organization

Specs exist so a human product owner can review them, and so coding agents have ground truth to implement and verify against. A spec the owner cannot review in minutes is a failed spec.

## Specs vs architecture

- `docs/specs/` owns **protocols and design philosophy** — wire formats, state machines, contracts, invariants. Language-agnostic: a spec never mentions Rust, crates, or implementation mechanics.
- `docs/architecture/` owns **how this project implements those protocols in Rust** — crate boundaries, runner runtime mechanics, WASM ABI, journals on disk, manifest schema, data paths. Architecture docs apply specs; they never redefine a protocol contract.
- A mechanism gap is a spec problem only when it is a protocol contract (what goes on the wire, who owns which state, what a peer may rely on). How a host delivers events into a WASM runner, how intents dispatch, how bytes stream inside this codebase — architecture material.

## Rules

1. **One file, one concern.** The `Owns:` line names exactly one contract. Two concerns in one file split into two files.
2. **Two A4 pages maximum.** Text alone fits one page (~60 lines); total file including diagrams and tables fits two pages — mechanically enforced as ≤ 120 lines per file. Past the budget, split into child files in the same folder; the parent keeps the abstract and links.
3. **Abstract first.** Every spec opens with an abstract of at most 5 sentences: what it is, what it owns, what it composes. The product owner reviews by reading abstracts top-down, drilling into one leaf at a time.
4. **Define once, reference forever.** An enum, constant, state machine, error code, or wire format lives normatively in exactly one file. Everywhere else links. A copied normative statement is a review defect — fix it before anything else.
5. **References point downward only.** `core` is the bottom layer; `app_sdk` composes `core`; sibling layers `apps` and `ui` each compose `core` and `app_sdk`; `operations` composes `core` only. A layer never links upward, never restates upward or sideways, and `apps` and `ui` never link to each other. `core` references nothing outside itself — it may *name* an upper layer in prose ("the UI layer owns presentation") but never links to it.
6. **Numbered reading order.** Files in each spec folder carry a two-digit prefix (`01-…`, `02-…`) in reading order — foundational first. Within `core` the prefix also encodes the stack order.
7. **Written for human review.** Structural diagrams are mermaid, never ASCII art (docs-style rule 21a); screen wireframes stay ASCII. If a rule cannot be shown visually, rewrite it until it can. Reviewers never decode prose walls.
8. **Simplest form that is complete.** Load-bearing rules are never dropped to fit the budget — compression targets prose and duplication first. But when a mechanism is genuinely undecided, `TBD: <question>` beats invented detail.
9. **Constants live in code.** Exact tuning numbers are `code const` entries in the spec's constants table. The spec owns the constraint between values when interop depends on it (e.g. `MAX_DATAGRAM` ≥ 1200), never the tuning value itself. Wire-format discriminants, field widths, and structural bounds required for interoperability are format rules and are written exactly.

## Machine enforcement

`scripts/check-docs-density.sh` enforces prose density and single-claim rules. Extend it or sibling scripts to enforce, per spec folder:

- ≤ 120 lines per file
- reverse links: no file in `core/` links to `app_sdk/`/`apps/`/`ui/`; no file in `app_sdk/` links to `apps/`/`ui/`; `apps/` and `ui/` never link to each other
- numbered prefix present on every spec file except `README.md`

A rule that cannot be machine-checked dies — rule 10 of docs-style ("split past ~200 lines") was ignored for months until enforcement existed.
