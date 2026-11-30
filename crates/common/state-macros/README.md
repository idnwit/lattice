# lattice-state-macros

`#[derive(Synced)]` for app state structs.

## Responsibilities

- [`macro@Synced`]: implements `lattice_state::Synced` for a struct with named fields and emits
  its `<Name>Change` type.

Contract: `docs/architecture/06-apps.md` › State.

Not responsible for:

- The `Synced` trait, the synced types and their laws. They live in `lattice-state`.
- Enums, tuple structs and generic structs. The derive refuses them with a compile error.

Ported from realtime-workspace rtf-macros (RFC-0005 §6); only the `Synced` derive.

## Design

- Use it through `lattice-state` (`use lattice_state::Synced;`): the trait and the derive share
  the name, as serde's do.
- Generated code names `::lattice_state` and `::lattice_state::__private::serde`, so an app
  needs no direct `serde` path for the generated change type.
- `#[lattice(crate = "path")]` on the struct names `lattice-state` when it is not
  `::lattice_state`.
- `<Name>Change` has one `Option<<F as Synced>::Change>` per field, with the struct's
  visibility. Every field is always encoded (`None` without a draft), in field order.
- `rev` is the saturating sum of the fields' revisions.

## Usage

A proc-macro crate cannot use its own derive in a doctest. See the Usage section of
`lattice-state` for a compiled example.

```rust,ignore
use lattice_state::{List, Synced, Value};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize, Synced)]
pub struct Shape {
    x: Value<i32>,
    label: Value<String>,
    points: List<Value<(i32, i32)>>,
}
```

## Errors

The derive emits a compile error for a non-struct (`Synced: expected a struct`), unnamed fields
(`Synced: expected named fields`), generics (`Synced: generic structs are not supported`), and
a `#[lattice(...)]` key other than `crate`.
