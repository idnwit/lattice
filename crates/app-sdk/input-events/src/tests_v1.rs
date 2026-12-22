use crate::{
    IE_MAX_EVENT_BYTES, IE_MAX_EVENTS_PER_SECOND, IE_MAX_PASTE_BYTES, IE_MAX_PENDING_EVENTS,
    InputEvent, InputEventError, InputEventRecord, KeyName, MouseAction, MouseButton, decode_event,
    encode_event, validate_event,
};

fn record(event: InputEvent) -> InputEventRecord {
    InputEventRecord {
        key: "a".to_owned(),
        event,
    }
}

fn mouse(action: MouseAction, button: MouseButton) -> InputEvent {
    InputEvent::Mouse {
        action,
        button,
        col: 0,
        row: 0,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    }
}

#[test]
fn v1_constants_match_the_contract() {
    assert_eq!(IE_MAX_EVENT_BYTES, 65_536);
    assert_eq!(IE_MAX_PASTE_BYTES, 65_408);
    assert_eq!(IE_MAX_PENDING_EVENTS, 256);
    assert_eq!(IE_MAX_EVENTS_PER_SECOND, 1_000);
}

#[test]
fn paste_and_mouse_have_golden_bytes() {
    assert_eq!(
        encode_event(&record(InputEvent::Paste {
            text: "hi".to_owned()
        })),
        [1, 97, 4, 2, 104, 105]
    );
    assert_eq!(
        encode_event(&record(InputEvent::Mouse {
            action: MouseAction::Press,
            button: MouseButton::Left,
            col: 10,
            row: 20,
            shift: true,
            ctrl: false,
            alt: false,
            meta: true,
        })),
        [1, 97, 5, 0, 1, 10, 20, 1, 0, 0, 1]
    );
}

#[test]
fn mouse_action_and_button_tags_are_append_only() {
    for (action, tag) in [
        (MouseAction::Press, 0_u8),
        (MouseAction::Release, 1),
        (MouseAction::Motion, 2),
        (MouseAction::Wheel, 3),
    ] {
        let button = match action {
            MouseAction::Press | MouseAction::Release => MouseButton::Left,
            MouseAction::Motion => MouseButton::None,
            MouseAction::Wheel => MouseButton::WheelUp,
        };
        let bytes = encode_event(&record(mouse(action, button)));
        assert_eq!(bytes.get(3), Some(&tag), "action={action:?}");
    }
    for (button, tag) in [
        (MouseButton::None, 0_u8),
        (MouseButton::Left, 1),
        (MouseButton::Middle, 2),
        (MouseButton::Right, 3),
        (MouseButton::WheelUp, 4),
        (MouseButton::WheelDown, 5),
        (MouseButton::WheelLeft, 6),
        (MouseButton::WheelRight, 7),
    ] {
        let action = match button {
            MouseButton::None => MouseAction::Motion,
            MouseButton::Left | MouseButton::Middle | MouseButton::Right => MouseAction::Press,
            _ => MouseAction::Wheel,
        };
        let bytes = encode_event(&record(mouse(action, button)));
        assert_eq!(bytes.get(4), Some(&tag), "button={button:?}");
    }
}

#[test]
fn function_key_names_use_tags_14_through_25() {
    let names = [
        (KeyName::F1, 14_u8),
        (KeyName::F2, 15),
        (KeyName::F3, 16),
        (KeyName::F4, 17),
        (KeyName::F5, 18),
        (KeyName::F6, 19),
        (KeyName::F7, 20),
        (KeyName::F8, 21),
        (KeyName::F9, 22),
        (KeyName::F10, 23),
        (KeyName::F11, 24),
        (KeyName::F12, 25),
    ];
    for (name, tag) in names {
        let input = record(InputEvent::Key {
            name,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        });
        let bytes = encode_event(&input);
        assert_eq!(bytes.get(3), Some(&tag), "name tag");
        assert_eq!(decode_event(&bytes), Ok(input));
    }
    let golden = encode_event(&record(InputEvent::Key {
        name: KeyName::F1,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    }));
    assert_eq!(golden, [1, 97, 2, 14, 0, 0, 0, 0]);
}

#[test]
fn v1_events_roundtrip_canonically() {
    let events = [
        InputEvent::Paste {
            text: "hello\nworld".to_owned(),
        },
        InputEvent::Mouse {
            action: MouseAction::Wheel,
            button: MouseButton::WheelDown,
            col: 255,
            row: 95,
            shift: true,
            ctrl: true,
            alt: true,
            meta: true,
        },
        InputEvent::Key {
            name: KeyName::F12,
            shift: true,
            ctrl: false,
            alt: true,
            meta: false,
        },
    ];
    for event in events {
        let input = record(event);
        let bytes = encode_event(&input);
        assert_eq!(decode_event(&bytes), Ok(input));
    }
}

#[test]
fn paste_text_bound_is_enforced() {
    let at_bound = record(InputEvent::Paste {
        text: "x".repeat(IE_MAX_PASTE_BYTES),
    });
    assert_eq!(validate_event(&at_bound), Ok(()));
    let bytes = encode_event(&at_bound);
    assert!(bytes.len() <= IE_MAX_EVENT_BYTES);
    assert_eq!(decode_event(&bytes), Ok(at_bound));
    let over = record(InputEvent::Paste {
        text: "x".repeat(IE_MAX_PASTE_BYTES + 1),
    });
    assert_eq!(
        validate_event(&over),
        Err(InputEventError::Bound {
            what: "paste-bytes"
        })
    );
    assert_eq!(
        decode_event(&encode_event(&over)),
        Err(InputEventError::Bound {
            what: "paste-bytes"
        })
    );
}

#[test]
fn mouse_action_button_pairs_are_validated() {
    let valid = [
        (MouseAction::Press, MouseButton::Left),
        (MouseAction::Press, MouseButton::Middle),
        (MouseAction::Press, MouseButton::Right),
        (MouseAction::Release, MouseButton::Left),
        (MouseAction::Release, MouseButton::Middle),
        (MouseAction::Release, MouseButton::Right),
        (MouseAction::Motion, MouseButton::None),
        (MouseAction::Motion, MouseButton::Left),
        (MouseAction::Motion, MouseButton::Middle),
        (MouseAction::Motion, MouseButton::Right),
        (MouseAction::Wheel, MouseButton::WheelUp),
        (MouseAction::Wheel, MouseButton::WheelDown),
        (MouseAction::Wheel, MouseButton::WheelLeft),
        (MouseAction::Wheel, MouseButton::WheelRight),
    ];
    for (action, button) in valid {
        let input = record(mouse(action, button));
        assert_eq!(validate_event(&input), Ok(()), "case={action:?}/{button:?}");
        assert_eq!(
            decode_event(&encode_event(&input)),
            Ok(input),
            "case={action:?}/{button:?}"
        );
    }
    let buttons = [
        MouseButton::None,
        MouseButton::Left,
        MouseButton::Middle,
        MouseButton::Right,
        MouseButton::WheelUp,
        MouseButton::WheelDown,
        MouseButton::WheelLeft,
        MouseButton::WheelRight,
    ];
    let actions = [
        MouseAction::Press,
        MouseAction::Release,
        MouseAction::Motion,
        MouseAction::Wheel,
    ];
    for action in actions {
        for button in buttons {
            let allowed = valid.contains(&(action, button));
            let got = validate_event(&record(mouse(action, button)));
            if allowed {
                assert_eq!(got, Ok(()), "case={action:?}/{button:?}");
            } else {
                assert_eq!(
                    got,
                    Err(InputEventError::InvalidMousePair),
                    "case={action:?}/{button:?}"
                );
            }
        }
    }
}

#[test]
fn malformed_v1_event_tags_and_trailing_bytes_reject() {
    let decode_err = |bytes: &[u8]| {
        assert_eq!(decode_event(bytes), Err(InputEventError::Decode));
    };
    decode_err(&[1, 97, 4]);
    decode_err(&[1, 97, 5, 4, 1, 0, 0, 0, 0, 0, 0]);
    decode_err(&[1, 97, 5, 0, 8, 0, 0, 0, 0, 0, 0]);
    let mut trailing = encode_event(&record(InputEvent::Paste {
        text: "x".to_owned(),
    }));
    trailing.push(0);
    decode_err(&trailing);
    let mut nonminimal = encode_event(&record(InputEvent::Paste {
        text: "x".to_owned(),
    }));
    nonminimal[0] = 0x81;
    nonminimal.insert(1, 0x00);
    decode_err(&nonminimal);
}

#[test]
fn key_labels_join_modifiers_in_spec_order() {
    let key = |name, shift, ctrl, alt, meta| InputEvent::Key {
        name,
        shift,
        ctrl,
        alt,
        meta,
    };
    let cases = [
        (
            key(KeyName::Enter, true, true, true, true),
            "ctrl+alt+shift+meta+enter",
        ),
        (
            key(
                KeyName::Character("A".to_owned()),
                false,
                true,
                false,
                false,
            ),
            "ctrl+a",
        ),
        (
            key(KeyName::Character("Z".to_owned()), true, false, true, true),
            "alt+shift+meta+z",
        ),
        (
            key(
                KeyName::Character("é".to_owned()),
                false,
                false,
                false,
                false,
            ),
            "é",
        ),
        (
            key(KeyName::ArrowUp, false, false, false, false),
            "arrow_up",
        ),
        (
            key(KeyName::PageDown, false, false, false, false),
            "page_down",
        ),
        (key(KeyName::F12, false, false, false, false), "f12"),
    ];
    assert_eq!(KeyName::ArrowUp.token(), "arrow_up");
    assert_eq!(KeyName::Character("Q".to_owned()).token(), "q");
    for (event, want) in cases {
        assert_eq!(event.label().as_deref(), Some(want), "want={want}");
    }
}

#[test]
fn paste_mouse_resize_submit_and_press_labels() {
    assert_eq!(
        InputEvent::Paste {
            text: "x".to_owned()
        }
        .label()
        .as_deref(),
        Some("paste")
    );
    assert_eq!(
        mouse(MouseAction::Press, MouseButton::Left)
            .label()
            .as_deref(),
        Some("mouse")
    );
    assert_eq!(
        InputEvent::Resize { cols: 1, rows: 1 }.label().as_deref(),
        Some("resize")
    );
    assert_eq!(
        InputEvent::Submit {
            text: String::new()
        }
        .label()
        .as_deref(),
        Some("(empty line)")
    );
    assert_eq!(
        InputEvent::Submit {
            text: "x".to_owned()
        }
        .label()
        .as_deref(),
        Some("enter")
    );
    assert_eq!(InputEvent::Press.label(), None);
}

#[test]
fn error_codes_include_mouse_pair() {
    assert_eq!(
        InputEventError::InvalidMousePair.code(),
        "input_event.invalid_mouse_pair"
    );
    assert_eq!(
        InputEventError::Bound {
            what: "paste-bytes"
        }
        .code(),
        "input_event.bound"
    );
}

#[test]
fn deterministic_v1_roundtrip_smoke() {
    let mut seed = 0x0bad_c0de_1234_5678_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let actions = [
        MouseAction::Press,
        MouseAction::Release,
        MouseAction::Motion,
        MouseAction::Wheel,
    ];
    let buttons = [
        MouseButton::None,
        MouseButton::Left,
        MouseButton::Middle,
        MouseButton::Right,
        MouseButton::WheelUp,
        MouseButton::WheelDown,
        MouseButton::WheelLeft,
        MouseButton::WheelRight,
    ];
    for _case in 0..500 {
        let action = actions[(next() % actions.len() as u64) as usize];
        let button = buttons[(next() % buttons.len() as u64) as usize];
        let event = InputEvent::Mouse {
            action,
            button,
            col: (next() % 256) as u32,
            row: (next() % 96) as u32,
            shift: next().is_multiple_of(2),
            ctrl: next().is_multiple_of(2),
            alt: next().is_multiple_of(2),
            meta: next().is_multiple_of(2),
        };
        let input = record(event);
        let bytes = encode_event(&input);
        if validate_event(&input).is_ok() {
            assert_eq!(decode_event(&bytes), Ok(input));
        } else {
            assert_eq!(decode_event(&bytes), Err(InputEventError::InvalidMousePair));
        }
    }
}

#[test]
fn class_tokens_match_ie_60() {
    let cases = [
        (InputEvent::Press, "press"),
        (
            InputEvent::Submit {
                text: String::new(),
            },
            "submit",
        ),
        (
            InputEvent::Key {
                name: KeyName::Enter,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
            "key",
        ),
        (
            InputEvent::Paste {
                text: String::new(),
            },
            "paste",
        ),
        (mouse(MouseAction::Press, MouseButton::Left), "mouse"),
        (InputEvent::Resize { cols: 1, rows: 1 }, "resize"),
    ];
    for (event, want) in cases {
        assert_eq!(event.class_token(), want, "want={want}");
    }
}

#[test]
fn ie_64_multi_press_has_golden_bytes_and_counts_two_or_three() {
    let event = record(InputEvent::MultiPress {
        count: 2,
        col: 10,
        row: 20,
    });
    assert_eq!(encode_event(&event), [1, 97, 6, 2, 10, 20]);
    assert_eq!(event.event.label().as_deref(), Some("multi_press"));
    assert_eq!(event.event.class_token(), "multi_press");
    for count in [0_u32, 1, 2, 3, 4] {
        let event = record(InputEvent::MultiPress {
            count,
            col: 0,
            row: 0,
        });
        assert_eq!(
            decode_event(&encode_event(&event)).is_ok(),
            (2..=3).contains(&count),
            "count={count}"
        );
    }
}
