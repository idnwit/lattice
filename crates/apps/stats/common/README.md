# lattice-stats-common

Pure Rust logic for the built-in `dev.lattice.stats` worker-mode app:

- Linux `/proc/stat`, `/proc/meminfo`, and `/proc/loadavg` parsers
- CPU busy-share delta calculation (hundredths of a percent, `0..=10000`)
- `metrics_history` v1 runner state management via `lattice-metrics`
- Vocabulary-v0 viewer rendering showing `—` for missing readings
