# AGENTS.md

Entry point for AI agents and humans working in this repo. Read this first, then the rule files it links.

## Project

**Lattice** — a peer-to-peer terminal for engineers who live in the shell.
Two node types: **workers** (run processes: `latticed-proc` + `latticed`) and **decks** (control centers: macOS and Linux desktop first, iOS next; web later). 100% Rust, deck UI on GPUI (D67).
Nodes talk E2E-encrypted over QUIC, relay-first then direct. No trusted server.
Shared state syncs as typed state trees with snapshots, deltas, and bounded journal resume. Features are WASM **apps** on a generic platform; **layouts** are data.
Coding agents (claude-code, codex, …) run on workers and show as **TTY** or **Visual** views.

Repo: https://github.com/idnwit/lattice · crate `lattice` (Rust, edition 2024). Early stage: specs lead, code follows.
Workflow: PR-only to `main`, rebase merge, Conventional Commits on every commit, release-plz (see `.rules/engineering.md`).

## Map

| Path | What |
|---|---|
| `docs/README.md` | Docs index |
| `docs/PRINCIPLES.md` | Project-wide product and system principles |
| `docs/ROADMAP.md` | Milestones R1–R9, scope, exit criteria |
| `ISSUES.md` | Known issues that are tracked and not fixed yet |
| `IMPROVEMENT.md` | Wanted improvements that are not scheduled yet |
| `docs/architecture/` | Historical pre-greenfield design reference plus active greenfield notes; transport restart decisions are not yet promoted here |
| `docs/specs/` | Normative contracts: `core/`, `app_sdk/`, `apps/`, `ui/`, and `operations/` |
| `docs/specs/ui/` | User-facing screens, flows, interactions, states, copy, and chords |
| `docs/design-system/` | Lattice design system: tokens, components, patterns |
| `docs/design-system/tokens.json` | Machine-readable tokens. Code imports from here |
| `docs/images/` | README screenshots, rendered from the design canvas. Re-render when the canvas changes |
| `.rules/` | Working rules. All apply, always |
| `crates/net/` | Active greenfield transport crates. Contracts and sans-IO engines first; adapters wire them |
| `crates/sync/` | Active greenfield data-sync crates: state, wire, owner, replica, channel |
| `crates/app-sdk/` | App-facing contract crates shared by deck, worker, and app guests |
| `crates/apps/` | Built-in demo app and test-only sample app packages |
| `crates/pairing/` | Pairing payload, config, and identity persistence crate |
| `crates/hosts/` | Reusable host runtime crates |
| `crates/log/` | Local structured log writer, rotation, retention, and redaction plumbing |
| `bins/` | Binaries, one crate each: the `lattice` development CLI, `lattice-relay`, `latticed`, and `lattice-deck` |
| `docker/` | Compose UI lab for manual agent e2e: relay, worker, and GPUI deck on host-built binaries; screenshots/interactions via `docker/dev.sh` ([architecture/17-dev-compose.md](docs/architecture/17-dev-compose.md)) |
| `brickie.toml` | Crate graph, root level; nested `crates/*/brickie.toml` hold each composite's crates. Edit only with `brickie design` |
| `BRICKIE.md` | Design philosophy for the crate graph: architecture as a zoomable map (OOP, KISS, DRY) |

## Sources of truth

1. **Design canvas** (visual): https://claude.ai/artifact/XgswugNGzHbdYaWjpYDDhe
2. **Simulator** (end-to-end UX flow): https://claude.ai/artifact/5rwS5TZeyK6fziD1YRM8ak
3. **This repo** (`docs/`): written reference derived from 1 and 2.

Conflict between them? Stop and ask. Do not pick one silently.

Reference implementation (non-normative): https://github.com/idnwit/wasm-apps-mvp — the GPUI plus WASM PoC the deck follows ([docs/architecture/decisions.md](docs/architecture/decisions.md), D67). It is not a source of truth: the reference is non-normative; where it differs, Lattice specs apply.

## Rules (read all)

- [.rules/response-style.md](.rules/response-style.md) — how to reply in chat: terse, payload exact.
- [.rules/docs-style.md](.rules/docs-style.md) — how to write docs and specs.
- [.rules/spec-organization.md](.rules/spec-organization.md) — spec size, layering, references, reading order.
- [.rules/design-change.md](.rules/design-change.md) — process for any UI/UX change.
- [.rules/engineering.md](.rules/engineering.md) — code, Rust, testing, commits.
- [.rules/spec-first.md](.rules/spec-first.md) — specs before code; how to update them.
- [.rules/architecture.md](.rules/architecture.md) — crate layering, forbidden edges, budgets, brickie.
- [.rules/verification.md](.rules/verification.md) — sans-IO cores, invariants, RED before GREEN, proofs.
- [.rules/review.md](.rules/review.md) — fresh-context review gates, structure lint.

## Verification (before every PR)

```sh
cargo fmt --all --check
cargo gc clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo gc test --workspace --all-features --locked
```

Build, run and test locally through `cargo gc` (`.rules/engineering.md`, Rust).
On Linux the workspace gates need the GPUI system libraries for the `bins/deck` GPUI deck (D67): `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. CI installs them.

```sh
brickie check --measure --format short
cargo deny check bans   # greenfield bans-only guard
```

Later, as each lands: `cargo deny check` (advisories, licenses), proptest with `PROPTEST_RNG_SEED`.

Test model (`.rules/verification.md`): automated tests are Rust component/in-process simulator tests plus real-binary integration tests; keep bash minimal. Docker Compose is only the manual agent e2e UI lab (`docker/dev.sh` commands, screenshots/input under `.generated/lab/<scenario>/`), not an automated assertion lane.

## Agent notes

- Scratch output goes to `.generated/<slug>/` (gitignored). Delete it when done.
- Git worktrees (e.g. `.claude/worktrees/`, gitignored) are temporary. When the work in one is merged or cherry-picked, remove it: check `git -C <path> status` is clean and `git cherry <target> <branch>` shows nothing unpicked, then `git worktree remove <path>`, `git worktree prune`, and `git branch -D <branch>`. Never leave a finished worktree or its branch behind.

## Hard rules

- English only in repo files.
- 100% Rust. No JS/TS in the product.
- Never invent product facts. Unknown → write `TBD:` with the question.
- Never hard-code a color, size, or timing that exists in `tokens.json`.
- State is shape + hue, never hue alone.
- Always build, run, test, check and lint locally through `cargo gc`, never plain `cargo`, so build output does not fill the disk. This binds subagents and private `CARGO_TARGET_DIR`s too; put it in every subagent brief (`.rules/engineering.md`, Rust).
- Do not commit, push, or open PRs unless asked.
