# lattice-sample-viewer

Test-only WASM `cdylib` guest exporting the `viewer` world of
`lattice:app@1.0.0` for the `dev.lattice.sample` pane app (ROADMAP R5.8).
It depends only on `lattice-app-guest`, forbids unsafe code, and imports
nothing.

It loads the runner state of `lattice-sample-runner` and renders this tree:

| Key | Widget | Content |
|---|---|---|
| `sample.root` | column | Root |
| `sample.count` | text | `Count: <count>` |
| `sample.bump` | button | `Bump`; a press emits action `bump` with an empty payload |

When the committed state arms mode `viewer`, `render` panics, so the deck
shows the failed placeholder for this instance only (WR-49).
