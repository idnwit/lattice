# lattice-stats-runner

WASM `runner` world guest (`lattice:app@1.4.0`) for `dev.lattice.stats`.
Samples `/proc/stat`, `/proc/meminfo`, and `/proc/loadavg` via global read-only
`fs` on `init` and each periodic `tick`.
