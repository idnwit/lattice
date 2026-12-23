# Install and update

Status: draft
Owns: `install.sh`, releases, program updates, install-time pairing, and platform builds.

Abstract: One command installs Lattice. The script asks what to install, downloads verified programs, writes the configuration, pairs the nodes, and starts the services of [08-user-services.md](08-user-services.md). It never changes existing configuration except to pin a peer or add a missing relay.

```mermaid
flowchart LR
    ask["ask: components, reach"] --> plan["show plan, confirm"]
    plan --> fetch["download and verify all"]
    fetch --> replace["replace changed programs"]
    replace --> config["config and pairing"]
    config --> services["services, app menu"]
```

## Components

| Component | Programs | Platforms |
|---|---|---|
| `deck` | `lattice-deck` or `Lattice.app`, `lattice` | Linux x86_64, macOS on Apple silicon |
| `worker` | `latticed`, `latticed-proc`, `lattice` | Linux |
| `relay` | `lattice-relay`, `lattice` | Linux |

- IU-1. Without a component argument the script asks which components to install, and offers only those of the platform.
- IU-2. On macOS the script asks nothing about components and installs the deck.
- IU-3. The script asks through `/dev/tty`, because its standard input is the download pipe.
- IU-4. Without a terminal, or with `--yes`, it asks nothing and needs a component argument on Linux.
- IU-5. It shows the plan before it changes anything, and `--dry-run` stops there without network use or writes.
- IU-6. An unknown argument or an invalid value stops the script before any change.
- IU-7. `uninstall` removes the services and every program the script installed, and keeps data directories.

## Reach and relay

| `--reach` | Worker address | Default when |
|---|---|---|
| `local` | `127.0.0.1` | the deck is installed on the same machine |
| `lan` | the address of the default route | only the worker is installed |
| `relay` | through the relay of `--relay` or `LATTICE_RELAY` | a relay is given |

- IU-8. The worker listens on UDP port `7100` unless `--port` names another, and the relay on `7000`.
- IU-35. A worker reached by `local` binds the loopback address only.
- IU-36. The relay form follows PAIR-37 of [../core/07-pairing-config.md](../core/07-pairing-config.md), and an invalid one asks again on a terminal and fails otherwise.
- IU-37. An existing `config.toml` keeps its addresses, and one of the other role stops the script.

## Data directories and pairing

- IU-38. The deck uses the default data directory of PAIR-15, so it starts without arguments.
- IU-39. The worker uses `lattice-worker` beside it, because one directory holds one role and one identity.
- IU-52. A new configuration carries the host name of the machine, which the other node shows.
- IU-40. A deck and a worker installed together are pinned to each other by the script.
- IU-41. A worker installed alone prints its pairing text, and a deck installed alone asks for that text or takes `--pair`.
- IU-42. After that, the deck side prints the one command that pins the deck on the worker.
- IU-43. A deck without a relay takes the relay named in the worker's pairing text.

## Versions and updates

Running the script again updates the programs. Assets are `<release>/<asset>` under the GitHub release downloads.

| Release | Made by | Assets |
|---|---|---|
| `dev` | every push to `main` | replaced each time |
| `vX.Y.Z` | every merged release PR, or a tag pushed by hand | never replaced |

- IU-9. `--version dev|vX.Y.Z` or `LATTICE_VERSION` selects the release, and otherwise the script offers `dev` and the 10 newest versions.
- IU-44. The default is the newest version, or `dev` while no version exists or when the last run installed `dev`.
- IU-54. Without a terminal, an unreadable version list stops the script instead of choosing `dev`.
- IU-13. Each installed binary reports its build version as the second field of `<binary> --version`.
- IU-14. A program is kept when its receipt equals the published asset checksum and the checksum of the installed file.
- IU-45. A receipt is written after each replacement, because the crate version does not change with every `dev` build.
- IU-16. The script downloads and verifies every needed asset before it replaces any program.
- IU-17. Every downloaded asset must match its `.sha256` before use.
- IU-18. A failed download or a wrong checksum changes nothing.
- IU-46. A release receives its assets only after every platform build passed.
- IU-53. `vX.Y.Z` names the set of programs built together, and a merged release PR raises its last number by one.

Asset names are `<package>-<target>.tar.gz`, except `lattice-deck-aarch64-apple-darwin.zip`.

## Platform builds

Continuous integration builds and packages the assets, and publishes them for `main` and for version tags.

| Target | Assets |
|---|---|
| `x86_64-unknown-linux-musl` | `latticed`, `latticed-proc`, `lattice`, `lattice-relay` |
| `aarch64-unknown-linux-musl` | `latticed`, `latticed-proc`, `lattice`, `lattice-relay` |
| `x86_64-unknown-linux-gnu` | `lattice-deck` |
| `aarch64-apple-darwin` | `lattice`, `lattice-relay`, `Lattice.app` |

- IU-29. macOS ships no worker assets while LP-2 of [07-latticed-proc.md](07-latticed-proc.md) defers its process adapter.
- IU-30. A `.tar.gz` asset holds one executable, named as its package, at the archive root.
- IU-31. The Linux deck is built against glibc 2.35 and uses the host's GPUI system libraries.
- IU-32. `Lattice.app` has bundle identifier `dev.lattice.deck` and its build version as bundle version.
- IU-33. `Lattice.app` carries an ad-hoc signature only and is not notarized.
- IU-34. Each `<asset>.sha256` holds one `sha256sum` line naming the asset file.

## Open questions

- TBD: What rule raises the first two numbers of `vX.Y.Z`, other than a tag pushed by hand?
- TBD: Should `Lattice.app` carry a CI run number as its build version?
- TBD: Which Developer ID signs and notarizes `Lattice.app`, and which icon do the decks use?
- TBD: Are x86_64 macOS or aarch64 Linux deck assets needed?
- TBD: Can the deck pin itself on the worker, so that IU-42 needs no command?
