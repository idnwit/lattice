use crate::{
    IE_MAX_EVENT_BYTES, InputEvent, InputEventError, InputEventRecord, KeyName, decode_event,
    encode_event, validate_event,
};

fn record(event: InputEvent) -> InputEventRecord {
    InputEventRecord {
        key: "a".to_owned(),
        event,
    }
}

fn malformed(bytes: &[u8]) {
    assert_eq!(decode_event(bytes), Err(InputEventError::Decode));
}

#[test]
fn input_event_variant_indices_have_golden_bytes() {
    assert_eq!(encode_event(&record(InputEvent::Press)), [1, 97, 0]);
    assert_eq!(
        encode_event(&record(InputEvent::Submit {
            text: "hi".to_owned()
        })),
        [1, 97, 1, 2, 104, 105]
    );
    assert_eq!(
        encode_event(&record(InputEvent::Key {
            name: KeyName::Enter,
            shift: true,
            ctrl: false,
            alt: true,
            meta: false,
        })),
        [1, 97, 2, 0, 1, 0, 1, 0]
    );
    assert_eq!(
        encode_event(&record(InputEvent::Resize { cols: 80, rows: 24 })),
        [1, 97, 3, 80, 24]
    );
}

#[test]
fn key_name_variant_indices_have_golden_bytes() {
    let names = [
        KeyName::Enter,
        KeyName::Escape,
        KeyName::Tab,
        KeyName::Backspace,
        KeyName::Delete,
        KeyName::ArrowUp,
        KeyName::ArrowDown,
        KeyName::ArrowLeft,
        KeyName::ArrowRight,
        KeyName::Home,
        KeyName::End,
        KeyName::PageUp,
        KeyName::PageDown,
    ];
    for (index, name) in names.into_iter().enumerate() {
        let bytes = encode_event(&record(InputEvent::Key {
            name,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        }));
        assert_eq!(bytes[3], index as u8, "index={index}");
    }
    let bytes = encode_event(&record(InputEvent::Key {
        name: KeyName::Character("é".to_owned()),
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    }));
    assert_eq!(bytes, [1, 97, 2, 13, 2, 195, 169, 0, 0, 0, 0]);
}

#[test]
fn every_variant_roundtrips_canonically() {
    let events = [
        InputEvent::Press,
        InputEvent::Submit {
            text: "submit text".to_owned(),
        },
        InputEvent::Key {
            name: KeyName::Character("x".to_owned()),
            shift: true,
            ctrl: true,
            alt: false,
            meta: true,
        },
        InputEvent::Resize { cols: 1, rows: 2 },
    ];
    for event in events {
        let input = record(event);
        let bytes = encode_event(&input);
        assert_eq!(decode_event(&bytes), Ok(input));
    }
}

#[test]
fn malformed_unknown_variant_and_trailing_bytes_reject() {
    malformed(&[]);
    malformed(&[1, 97, 4]);
    malformed(&[1, 97, 2, 14, 0, 0, 0, 0]);
    let mut trailing = encode_event(&record(InputEvent::Press));
    trailing.push(0);
    malformed(&trailing);
}

#[test]
fn noncanonical_varints_reject() {
    malformed(&[1, 97, 0x80, 0x00]);
    malformed(&[0x81, 0x00, 97, 0]);
}

#[test]
fn character_payload_must_be_one_unicode_scalar() {
    for text in ["", "ab", "é"] {
        let input = record(InputEvent::Key {
            name: KeyName::Character(text.to_owned()),
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        });
        assert_eq!(
            validate_event(&input),
            Err(InputEventError::InvalidCharacter),
            "text={text:?}"
        );
        assert_eq!(
            decode_event(&encode_event(&input)),
            Err(InputEventError::InvalidCharacter)
        );
    }
    let valid = record(InputEvent::Key {
        name: KeyName::Character("🦀".to_owned()),
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    });
    assert_eq!(validate_event(&valid), Ok(()));
}

#[test]
fn resize_dimensions_are_nonzero() {
    for (cols, rows) in [(0, 1), (1, 0), (0, 0)] {
        let input = record(InputEvent::Resize { cols, rows });
        assert_eq!(
            validate_event(&input),
            Err(InputEventError::ZeroResizeDimension)
        );
    }
}

#[test]
fn target_key_is_nonempty() {
    let input = InputEventRecord {
        key: String::new(),
        event: InputEvent::Press,
    };
    assert_eq!(validate_event(&input), Err(InputEventError::EmptyKey));
    assert_eq!(
        decode_event(&encode_event(&input)),
        Err(InputEventError::EmptyKey)
    );
}

#[test]
fn key_bound_follows_view_tree_key_shape() {
    let mut input = record(InputEvent::Press);
    input.key = "k".repeat(lattice_view_tree::MAX_NODE_KEY_BYTES);
    assert!(validate_event(&input).is_ok());
    input.key = "k".repeat(lattice_view_tree::MAX_NODE_KEY_BYTES + 1);
    assert_eq!(
        validate_event(&input),
        Err(InputEventError::Bound { what: "key-bytes" })
    );
}

#[test]
fn oversized_raw_bytes_reject_before_parsing() {
    let raw = vec![0u8; IE_MAX_EVENT_BYTES + 1];
    assert_eq!(
        decode_event(&raw),
        Err(InputEventError::Bound {
            what: "event-bytes"
        }),
        "raw oversized input rejects as a bound violation, not a decode error"
    );
    let boundary = vec![0u8; IE_MAX_EVENT_BYTES];
    assert_eq!(
        decode_event(&boundary),
        Err(InputEventError::Decode),
        "exactly-at-bound bytes still reach the parser"
    );
}

#[test]
fn serialized_size_bound_is_enforced() {
    let input = record(InputEvent::Submit {
        text: "x".repeat(IE_MAX_EVENT_BYTES),
    });
    assert_eq!(
        validate_event(&input),
        Err(InputEventError::Bound {
            what: "event-bytes"
        })
    );
    assert_eq!(
        decode_event(&encode_event(&input)),
        Err(InputEventError::Bound {
            what: "event-bytes"
        })
    );
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(InputEventError::Decode.code(), "input_event.decode");
    assert_eq!(InputEventError::EmptyKey.code(), "input_event.empty_key");
}
