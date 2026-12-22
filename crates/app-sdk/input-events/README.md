# lattice-input-events

Pure schema, validation, and canonical postcard encoding of Lattice input
events. Implements the serialized v0 and appended v1 vocabulary of
`docs/specs/app_sdk/02-input-events.md` and
`docs/specs/app_sdk/02-input-events-v1.md`. The crate owns no input delivery,
focus, viewer state, I/O, clocks, randomness, networking, or UI toolkit.

## Shape

One wire event is [`InputEventRecord`], the record `{ key, event }`, where
`key` is the target view-node key. [`InputEvent`] variant indices are fixed:
v0 uses `press = 0`, `submit = 1`, `key = 2`, and `resize = 3`; v1 appends
`paste = 4`, `mouse = 5`, and `multi_press = 6`. [`KeyName`] indices run from `enter = 0` through
`character = 13`, and v1 appends `f1 = 14` through `f12 = 25`. [`MouseAction`]
is `press = 0`, `release = 1`, `motion = 2`, `wheel = 3`; [`MouseButton`]
runs from `none = 0` through `wheel_right = 7`.

Construction is unchecked. Every wire boundary validates with
[`validate_event`] or decodes with [`decode_event`].

## Canonical encoding

[`encode_event`] emits canonical postcard. [`decode_event`] decodes with
postcard, re-encodes the value, and requires byte equality. Trailing bytes,
non-minimal varints, unknown enum variants, malformed UTF-8, and every
validation failure reject the complete event; no event is interpreted
partially. v0 event bytes and key-name tags are unchanged.

Validation enforces a non-empty target key, a maximum serialized size of
[`IE_MAX_EVENT_BYTES`], exactly one Unicode scalar value in a `character`
payload, nonzero resize columns and rows, paste text of at most
[`IE_MAX_PASTE_BYTES`], a multi-press count of 2 or 3, and valid mouse
action/button pairs. Press and release
take left, middle, or right; motion takes none or left, middle, or right;
wheel takes a wheel button. [`IE_MAX_PENDING_EVENTS`] and
[`IE_MAX_EVENTS_PER_SECOND`] carry the host delivery bounds.

## Labels

[`InputEvent::label`] returns the input-loss label for an event: key chords
join `ctrl`, `alt`, `shift`, `meta`, then the lowercase key token; paste,
mouse, resize, and multi press are `paste`, `mouse`, `resize`, and
`multi_press`; empty submit is
`(empty line)` and nonempty submit is `enter`. `Press` has no specified label
and returns `None`. [`InputEvent::class_token`] returns the IE-60 class token
`press`, `submit`, `key`, `paste`, `mouse`, `resize`, or `multi_press`.
[`KeyName::token`]
exposes the lowercase key token and ASCII-lowercases character keys.

## Errors

All failures are [`InputEventError`], with stable machine-readable
[`InputEventError::code`] values for input-loss reporting.
