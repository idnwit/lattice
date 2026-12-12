# lattice-demo-common

Pure Rust logic shared by the built-in `dev.lattice.demo` runner and viewer guests.

The crate owns the demo schema adapter, canonical state encoding, exact intent payload validation, view-tree construction, and input-event translation. It has no WIT or generated-glue dependency; thin guest crates own the ABI boundary.

`DEMO_MAX_NOTE_BYTES` is 1024 bytes. The demo spec leaves the concrete value to code, and this small bound keeps notes comfortably inside both input-event and intent-payload contract bounds.
