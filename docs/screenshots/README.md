# Screenshots

This directory collects user-visible proof screenshots for the PoC.

## Rules

1. Add screenshots only from a real running harness, never mockups.
2. Name files by milestone, date, and state, such as `r6-2026-01-deck-connected.png`.
3. Capture normal, loading, offline, failed, and degraded states when they exist.
4. Keep design mockups in `docs/images/`; this directory is implementation evidence.
5. The harness is the GPUI deck `bins/deck` ([../architecture/decisions.md](../architecture/decisions.md), D67).
6. Its headless capture test renders the running deck offscreen; `bins/deck/README.md` shows the command.

## Files

| File | Shows |
|---|---|
| `r4-2026-12-13-deck-wasm-demo-count-1.png` | GPUI deck, real WASM demo viewer and runner, count 1 after one increment over RPC |
| `r4-2026-12-13-deck-wasm-demo-offline.png` | The same deck after its worker connection closed: worker link `offline`, pane dimmed |
| `r5-2026-12-14-deck-runtime-demo-count-1.png` | The same deck with the demo provisioned and reconciled by the worker app runtime at its ID-36 singleton iid, count 1 |
| `deck-r4-mock-shell.png` | Historical: the removed NSH harness with its deterministic mock viewer, before D67 |
