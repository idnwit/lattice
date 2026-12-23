# Improvements

Wanted improvements that are not scheduled yet.
Defects stay in [ISSUES.md](ISSUES.md), normative behavior stays in `docs/specs/`, and milestones stay in [docs/ROADMAP.md](docs/ROADMAP.md).

| Rule | Detail |
|---|---|
| Id | `IMP-<n>`. Ids are never reused. |
| Priority | `high` blocks daily use, `medium` costs time every day, `low` is comfort |
| Detail | Each id links to its GitHub issue. |
| Close | Close the issue, and remove the row in the commit that delivers it. |

| Id | Priority | Improvement |
|---|---|---|
| [IMP-1](https://github.com/idnwit/lattice/issues/178) | high | One durable source of truth for the processes a worker runs |
| [IMP-4](https://github.com/idnwit/lattice/issues/181) | medium | Keep the last tab and the `+` button reachable with many tabs |
| [IMP-5](https://github.com/idnwit/lattice/issues/182) | medium | Search in the terminal |
| [IMP-6](https://github.com/idnwit/lattice/issues/183) | medium | Open links from the terminal |
| [IMP-7](https://github.com/idnwit/lattice/issues/184) | medium | Change the terminal font size |
| [IMP-8](https://github.com/idnwit/lattice/issues/185) | medium | Decide what happens to an empty tab after `exit` |
| [IMP-9](https://github.com/idnwit/lattice/issues/186) | low | Focus the terminal of a newly opened tab |
| [IMP-10](https://github.com/idnwit/lattice/issues/187) | low | Names for new sessions, which are still `Untitled` |
| [IMP-11](https://github.com/idnwit/lattice/issues/188) | low | Readable messages in place of codes such as `project.folder_denied` |
| [IMP-12](https://github.com/idnwit/lattice/issues/189) | medium | Normal text editing in dialog fields |

## IMP-1: one durable source of truth for processes

What is stored today:

| Data | Owner | After a `latticed` restart | After a `latticed-proc` stop or a reboot |
|---|---|---|---|
| Open terminals: id, app, package, project | `instances.toml` | kept | kept |
| Sessions, tabs, panes | `workspace.bin` | kept | kept |
| Running processes and their output | memory of `latticed-proc` | kept | lost |

So a reboot brings back each terminal with a fresh shell in the project folder.
The running program, its folder, and its output are gone.

- Proposal: the instance store says what should run, and `latticed-proc` only reports what does run.
- `latticed` compares the two at start and after each reconnect to `latticed-proc`, then starts what is missing.
- A running program cannot survive a reboot; only its launch facts and its output can be stored.
- TBD: Should a restored terminal open in its last folder?
- TBD: Should the last output be stored on disk, given that it can hold secrets?
- TBD: Should a program such as a coding agent start again by itself, or only the shell?

## IMP-4: many tabs

- At a window width of 1280, the sixth tab is cut and the `+` button is hidden.
- TBD: Do tabs shrink, scroll, or move into a list?
