# lattice-state

Synced data types for app state: values that record their own draft.

## Responsibilities

- The synced types an app's state is built from: [`Value`], [`Map`], [`List`], and
  `#[derive(Synced)]` for structs (`docs/architecture/06-apps.md` › State).
- Their laws: draft, commit, rollback, encode a change, apply a change on a replica.
- The one encoding of snapshots and changes: postcard (D19), via [`encode`] and [`decode`].

Each type records its own draft, so one reducer call costs O(touched), never O(state). The
runner commits a draft and encodes it as a change; a deck applies the decoded change on its
replica.

Not responsible for:

- I/O, streams or transport. The sync layer carries the encoded changes.
- Running reducers. The app runner decides when to commit or roll back.

Ported from realtime-workspace rtf-core (RFC-0005 §6).

## Design

Contract of [`Synced`]:

- A write goes through a method of the type. The old value is *moved* into the draft
  (`std::mem::replace`), never cloned. A container records each touched key once in its
  change space; the child it hands out with `get_mut` tracks itself.
- [`Synced::write_change`] encodes the draft as a change, by reference: the encoder reads the
  new values where they live ([`Draft`] is the draft as a serde value). Then
  [`Synced::commit`] drops the old values. [`Synced::rollback`] moves them back. All O(touched).
- [`Synced::apply`] puts a decoded [`Synced::Change`] on a replica. `write_change` and `Change`
  have one encoding: postcard, canonical by struct field order and `BTreeMap` key order. Every
  field is always written: postcard cannot skip one.
- `Serialize` / `Deserialize` of a type is its snapshot: the current value, no draft.
- [`Value`] and [`Map`] read their committed value while a draft is open (`committed…`).
- No type here is `Clone`. One reducer call runs at a time, so nothing is shared.
- [`Synced::rev`] is the node's revision, for a UI only. It grows whenever what the node shows
  may have changed (a write, a `get_mut`, a rollback of a draft, an apply). A leaf holds a
  [`Revision`]; a container bumps its own on every path to its items, so its revision covers
  them; a derived struct sums its fields. Never encoded.

Key items: [`Synced`] (trait and derive, same name, as serde does); [`Value`], [`Map`] (with
[`MapOp`]), [`List`] (with [`ListChange`]); [`Draft`]; [`encode`], [`decode`],
[`decode_borrowed`]; [`Revision`]; [`Key`], what a [`Map`] can be keyed by.

## Usage

```rust
use lattice_state::{Draft, List, Map, Synced, Value, decode, encode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, PartialEq, Serialize, Deserialize, Synced)]
struct Board {
    title: Value<String>,
    cards: List<Value<String>>,
    votes: Map<String, Value<u32>>,
}

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut board = Board::default();
// A replica starts from a snapshot.
let mut replica: Board = decode(&encode(&board)?)?;

// One reducer call: write through the types' methods.
board.title.set("Sprint".to_owned());
board.cards.push(Value::new("ship it".to_owned()));
board.votes.insert("ana".to_owned(), Value::new(1));

// Accepted: encode the draft as a change, then commit.
let change = encode(&Draft(&board))?;
board.commit();

// The replica follows by the change alone.
replica.apply(decode(&change)?)?;
assert_eq!(replica, board);
# Ok(())
# }
```

## Errors

- [`ApplyError`]: `Dirty`, `Missing`, `OutOfRange`, `Decode`, with a stable
  [`ApplyError::code`]. After a failed apply the value is unspecified: reload a snapshot.
- [`EncodeError`]: the value's `Serialize` does not fit postcard; [`EncodeError::code`].

## Invariants

Tested in `tests/synced.rs` and `tests/props.rs`:

- `apply` of the written change on a replica gives the same value.
- `rollback` gives the last committed value.
- Decode then encode of a change gives the same bytes.
- `apply` on a value with a draft is refused ([`ApplyError::Dirty`]).
- A write, a rollback of a draft and an apply raise `rev`; a read does not.
