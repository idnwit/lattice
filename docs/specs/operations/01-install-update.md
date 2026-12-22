# Install and update

Status: draft
Owns: installer behavior, release channels, per-binary updates, worker relay bootstrap, and user services.
Composes `../core/06-system-model.md`, `../core/01-connectivity.md`, and `../core/04-sync-protocol.md`; it must not redefine their semantics.

Abstract: The installer delivers verified Lattice binaries and keeps them current per channel. Worker install is the single owner of relay bootstrap: it captures the relay answer once and writes it to `config.toml`.

The installer downloads verified binaries, preserves existing configuration, and updates only changed components.

- `stable` is the default channel; `dev` is the rolling development channel selected explicitly.
- Every asset has a matching `.sha256` file.
- A failed download or checksum changes nothing already installed.
- Worker install asks for a relay only when needed.
- Existing `config.toml` is never changed.
- R9 deployments start `latticed-proc serve` before `latticed`, with no user-service registration or supervision.
- In-place `latticed-proc` upgrade is post-R9; R9 installs replace binaries only after stopping any running daemon, ending its sessions.

## Relay bootstrap

This section is the single owner of install-time relay prompting and `--relay`/`LATTICE_RELAY` behavior.
The relay protocol itself — connect, discovery, forward with `conn_id` — is owned by `../core/01-connectivity.md` and not restated here.

- IU-1. `install.sh worker` and `install.sh all` ask for a relay through `/dev/tty` when no flag or environment answer exists.
- IU-2. The choices are `none` and a self-hosted `udp://host:port` URL.
  - `none` is the default.
- IU-3. `--relay` or `LATTICE_RELAY` supplies the answer without asking.
- IU-4. An invalid relay asks again on a terminal and fails with `config.invalid_value` otherwise.
- IU-5. The installer creates the data directory using the same resolution as `latticed`.
- IU-6. A missing `config.toml` receives `relay.addr` through `lattice config set`.
- IU-7. An existing `config.toml` is left unchanged.
  - The installer prints the current value and warns about an ignored request.
- IU-8. `--dry-run` prints the relay it would write and asks nothing.

## Channels and binary updates

- IU-9. `--version stable|dev` or `LATTICE_VERSION` selects the channel.
  - `latest` means `stable`.
- IU-10. A 404 or fetch error for `<channel>/versions.txt` stops the install; callers select `dev` explicitly via `--version dev` or `LATTICE_VERSION=dev`.
- IU-11. `versions.txt` holds one `<package> <build version>` line per binary.
- IU-12. A required package missing from `versions.txt` fails the install.
- IU-13. Each installed binary reports its build version as the second field of `<binary> --version`.
- IU-14. An equal installed version is kept.
  - Any other outcome downloads and replaces that binary.
- IU-15. A missing, failing, slow, or unparsable `--version` result counts as a different version.
- IU-16. The installer downloads every required asset before replacing any binary.
- IU-17. Every downloaded asset must match its `.sha256` before use.
- IU-18. `install.sh deck` reads `lattice-deck --version` inside `Lattice.app` per IU-13.
  - When missing or unparsable, `install.sh deck` replaces `Lattice.app` per IU-15.
- IU-19. `--dry-run` uses no network and prints installed versions plus conditional actions.

Asset names are `<package>-<target>.tar.gz`, except `lattice-deck-aarch64-apple-darwin.zip`.

| Binary | Package |
|---|---|
| `latticed` | `latticed` |
| `latticed-proc` | `latticed-proc` |
| `lattice` | `lattice` |
| `lattice-relay` | `lattice-relay` |
| `Lattice.app` | `lattice-deck` |

## Platform builds

Continuous integration builds and packages the assets. It publishes nothing.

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

## User services (post-R9)

R9 registers no user services, writes no `latticed-proc.prev`, and has no in-place daemon upgrade; these rules activate only after R9, and `latticed-proc` upgrade remains gated on D60.

- IU-20. After R9, worker install registers `latticed-proc` and `latticed` as user services.
- IU-21. Linux uses `systemctl --user`; macOS uses LaunchAgents.
- IU-22. `latticed-proc` starts before `latticed`.
- IU-23. `--no-service` skips service installation and prints manual start instructions.
- IU-24. After R9, a replaced `latticed-proc` remains available as `latticed-proc.prev`.
- IU-25. After D60 lands, a running `latticed-proc` may upgrade in place when supported.
  - Its pid, children, and PTYs survive.
- IU-26. A daemon too old for in-place upgrade requires a restart and ends sessions.
- IU-27. `latticed` restarts when it or `latticed-proc` changed, or when `latticed-proc` upgraded.
- IU-28. A missing service manager warns and continues like `--no-service`.

## Open questions

- TBD: Should one binary be pinnable to an explicit version?
- TBD: What are the final unit names, file locations, and log locations?
- TBD: Should user services start before login where the OS supports it?
- TBD: Should `install.sh all` offer the installed relay as the worker relay?
- TBD: How are build assets and `versions.txt` published to `stable` and `dev`?
- TBD: Should the build version carry the commit, and `Lattice.app` a CI run number, as the historical decision D62 proposed?
- TBD: Which Developer ID signs and notarizes `Lattice.app`, and which icon does it use?
- TBD: Does the Linux deck need a desktop entry and a declared runtime library list?
- TBD: Are x86_64 macOS or aarch64 Linux deck assets needed?
