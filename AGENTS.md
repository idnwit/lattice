# AGENTS.md

Entry point for AI agents and humans working in this repo. Read this first, then the rule files it links.

## Project

**Lattice** — a peer-to-peer terminal for engineers who live in the shell.
Two node types: **workers** (run processes: `latticed-proc` + `latticed`) and **decks** (control centers: macOS and iOS; web later). 100% Rust, UI on NSH.
Nodes talk E2E-encrypted over QUIC, relay-first then direct. No trusted server.
Everything syncs as streams (Log, State, Series, Doc). Features are WASM **apps** on a generic platform; **layouts** are data.
Coding agents (claude-code, codex, …) run on workers and show as **TTY** or **Visual** views.

Repo: https://github.com/idnwit/lattice · crate `lattice` (Rust, edition 2024). Early stage: specs lead, code follows.
Workflow: PR-only to `main`, rebase merge, Conventional Commits on every commit, release-plz (see `.rules/engineering.md`).

## Map

| Path | What |
|---|---|
| `docs/README.md` | Docs index |
| `docs/ROADMAP.md` | Milestones M1–M4, scope, exit criteria |
| `docs/architecture/` | Platform design: transport, sync, identity, worker, deck, apps, layouts. Decision log |
| `docs/specs/` | Normative contracts: three core specs plus `features/` |
| `docs/specs/ui/` | User-facing screens, flows, interactions, states, copy, and chords |
| `docs/design-system/` | Lattice design system: tokens, components, patterns |
| `docs/design-system/tokens.json` | Machine-readable tokens. Code imports from here |
| `docs/images/` | README screenshots, rendered from the design canvas. Re-render when the canvas changes |
| `.rules/` | Working rules. All apply, always |
| `bins/` | Binaries, one crate each: `latticed`, `latticed-proc`, `deck`, `cli`, `relay`. Leaf bricks at L0 |
| `crates/` | Library crates, one folder per composite: `hosts`, `net`, `apps`, `common`. Each is a composite brick with its own `brickie.toml` and `README.md`; one crate per leaf brick |
| `crates/apps/{echo,terminal}` | Built-in apps, one crate each (marked by `app.toml`), built to WASM packages (D44) |
| `brickie.toml` | Crate graph, root level (binaries and composites); nested `crates/*/brickie.toml` hold each composite's crates. Edit only with `brickie design` |
| `BRICKIE.md` | Design philosophy for the crate graph: architecture as a zoomable map (OOP, KISS, DRY) |

## Sources of truth

1. **Design canvas** (visual): https://claude.ai/artifact/XgswugNGzHbdYaWjpYDDhe
2. **Simulator** (end-to-end UX flow): https://claude.ai/artifact/5rwS5TZeyK6fziD1YRM8ak
3. **This repo** (`docs/`): written reference derived from 1 and 2.

Conflict between them? Stop and ask. Do not pick one silently.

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

```sh
brickie check --measure --format short
cargo deny check bans   # deny.toml `wrappers`: which crate may use which
scripts/check-proc-deps.sh   # latticed-proc uses only lattice-proc-ipc, lattice-proc-state and rustix
scripts/check-budgets.sh   # per-crate line budgets, tests excluded
scripts/release-stable-test.sh && scripts/install-test.sh   # the rolling stable release and install.sh updates, on fakes (D62)
```

Later, as each lands: `cargo deny check` (advisories, licenses), proptest with `PROPTEST_RNG_SEED`.

## Agent notes

- A nested `AGENTS.md` adds to and overrides this one for its directory (`bins/latticed-proc`; planned: `crates/hosts/proc/ipc`).
- Scratch output goes to `.generated/<slug>/` (gitignored). Delete it when done.
- Git worktrees (e.g. `.claude/worktrees/`, gitignored) are temporary. When the work in one is merged or cherry-picked, remove it: check `git -C <path> status` is clean and `git cherry <target> <branch>` shows nothing unpicked, then `git worktree remove <path>`, `git worktree prune`, and `git branch -D <branch>`. Never leave a finished worktree or its branch behind.

## Hard rules

- English only in repo files.
- 100% Rust. No JS/TS in the product (NSH pure-Rust mode, no TSX).
- Never invent product facts. Unknown → write `TBD:` with the question.
- Never hard-code a color, size, or timing that exists in `tokens.json`.
- State is shape + hue, never hue alone.
- Do not commit, push, or open PRs unless asked.
