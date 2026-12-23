# User services

Status: draft
Owns: the background services that `install.sh` registers, their order, and their restart behavior.
Composes [05-latticed.md](05-latticed.md), [07-latticed-proc.md](07-latticed-proc.md), and [04-relay.md](04-relay.md); it does not redefine their contracts.

Abstract: The installer of [01-install-update.md](01-install-update.md) runs the worker and the relay as systemd user services. Two services hold the worker, so an update of `latticed` never ends a running program. Programs still end when `latticed-proc` stops.

```mermaid
flowchart LR
    systemd["systemd --user"] --> proc["latticed-proc.service"]
    systemd --> daemon["latticed.service"]
    systemd --> relay["lattice-relay.service"]
    daemon -- "Wants, After" --> proc
```

| Unit | Command |
|---|---|
| `latticed-proc.service` | `latticed-proc --data-dir <worker dir> serve` |
| `latticed.service` | `latticed --data-dir <worker dir> run --bind <address>` |
| `lattice-relay.service` | `lattice-relay --listen 0.0.0.0:7000` |

## Rules

- IU-20. A worker install registers `latticed-proc` and `latticed`, and a relay install registers `lattice-relay`.
- IU-21. Linux uses `systemctl --user`, and no service needs root.
- IU-22. `latticed-proc` starts before `latticed`, and `latticed` starts again on its own when the socket is not ready yet.
- IU-23. `--no-service` registers nothing and prints the commands to start by hand.
- IU-28. Without a systemd user session the script warns and continues like `--no-service`.
- IU-47. A service that fails restarts after 2 s, and stays stopped after 10 starts within 60 s.
- IU-48. The script asks systemd to keep user services running without a login, and prints the command when that needs root.
- IU-27. Every run of the installer restarts `latticed`, which keeps running programs per LD-32.
- IU-49. A changed `latticed-proc` that is running restarts only after the user agrees, because its programs end.
- IU-50. Without a terminal to ask on, the old `latticed-proc` keeps running and the script prints the restart command.
- IU-51. Stopping `latticed-proc` signals only the daemon, so a detached program such as a `tmux` server survives.

## Logs

The programs write their own logs per [02-logs.md](02-logs.md). `journalctl --user -u <unit>` shows start failures.

## Open questions

- TBD: Which terminals return after `latticed-proc` stops or the machine restarts (IMP-1 of [IMPROVEMENT.md](../../../IMPROVEMENT.md))?
- TBD: Should macOS services use LaunchAgents once LP-2 brings a macOS worker?
- TBD: After D60 lands, does a running `latticed-proc` upgrade in place and keep `latticed-proc.prev`?
