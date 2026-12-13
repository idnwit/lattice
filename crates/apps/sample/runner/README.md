# lattice-sample-runner

Test-only WASM `cdylib` guest exporting the `runner` world of
`lattice:app@1.0.0` for the `dev.lattice.sample` pane app (ROADMAP R5.8).
It depends only on `lattice-app-guest`, forbids unsafe code, and imports
nothing.

## State

The root is a map with two entries; no schema validator is registered for
it (SP-118).

| Key | Type | Meaning |
|---|---|---|
| `count` | number | Times `bump` ran |
| `armed` | string | Armed failure mode: empty, `loop`, `grow`, `panic`, or `viewer` |

## Intents

Every payload must be empty; anything else is an app error with no state
change.

| Action | Effect |
|---|---|
| `bump` | `count` plus 1 |
| `arm_loop`, `arm_grow`, `arm_panic`, `arm_viewer` | Commits that mode in `armed` |
| `crash` | Runs the armed mode: loops forever, grows memory past the instance cap, or panics |

`load` of an armed `loop`, `grow`, or `panic` state misbehaves the same way,
so every recovery transaction fails until the host marks the instance
`failed` (WR-55). Mode `viewer` leaves the runner healthy and makes the
viewer's `render` trap (WR-49).
