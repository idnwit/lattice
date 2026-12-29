# lattice-echo-runner

WASM runner-world guest of the test-only `dev.lattice.echo` latency app. It
spawns the manifest's `echo` template (`cat` on a raw PTY), writes `send`
intent payloads to it, and accumulates its output into the echo state.
