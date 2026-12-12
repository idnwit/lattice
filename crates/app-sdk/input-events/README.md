# lattice-input-events

Pure schema, validation, and canonical postcard encoding of Lattice input
events. Implements the serialized v0 vocabulary of
`docs/specs/app_sdk/02-input-events.md`. The crate owns no input delivery,
focus, viewer state, I/O, clocks, randomness, networking, or UI toolkit.

## Shape

One wire event is [`InputEventRecord`], the record `{ key, event }`, where
`key` is the target view-node key. [`InputEvent`] variant indices are fixed:
`press = 0`, `submit = 1`, `key = 2`, and `resize = 3`. [`KeyName`] variant
indices are fixed from `enter = 0` through `character = 13`.

Construction is unchecked. Every wire boundary validates with
[`validate_event`] or decodes with [`decode_event`].

## Canonical encoding

[`encode_event`] emits canonical postcard. [`decode_event`] decodes with
postcard, re-encodes the value, and requires byte equality. Trailing bytes,
non-minimal varints, unknown enum variants, malformed UTF-8, and every
validation failure reject the complete event; no event is interpreted
partially.

Validation enforces a non-empty target key, a maximum serialized size of
[`IE_MAX_EVENT_BYTES`], exactly one Unicode scalar value in a `character`
payload, and nonzero resize columns and rows. The v0 vocabulary deliberately
has no focus, blur, text-change, selection, pointer-motion, drag, hover,
scroll, paste, or gesture events.

## Errors

All failures are [`InputEventError`], with stable machine-readable
[`InputEventError::code`] values for input-loss reporting.
