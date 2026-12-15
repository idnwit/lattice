use lattice_input_events::{MouseAction, MouseButton};

use crate::error::EmulatorError;
use crate::input::MouseRequest;
use crate::input_key::push_decimal;
use crate::modes::{Modes, MouseEncoding, MouseMode};

pub(crate) fn encode_mouse(
    modes: &Modes,
    cols: u32,
    rows: u32,
    request: &MouseRequest,
) -> Result<Vec<u8>, EmulatorError> {
    if !valid_mouse_pair(request.action(), request.button()) {
        return Err(EmulatorError::BadRequest);
    }
    if modes.mouse_mode == MouseMode::None {
        return Ok(Vec::new());
    }
    if request.col() >= cols || request.row() >= rows {
        return Ok(Vec::new());
    }
    if !reports_event(modes.mouse_mode, request.action(), request.button()) {
        return Ok(Vec::new());
    }
    let Some(code) = mouse_code(request.action(), request.button(), modes.mouse_encoding) else {
        return Ok(Vec::new());
    };
    let bits = modifiers_bits(request);
    encode_mouse_event(modes.mouse_encoding, request, code, bits)
}

fn valid_mouse_pair(action: MouseAction, button: MouseButton) -> bool {
    match action {
        MouseAction::Press | MouseAction::Release => matches!(
            button,
            MouseButton::Left | MouseButton::Middle | MouseButton::Right
        ),
        MouseAction::Motion => matches!(
            button,
            MouseButton::None | MouseButton::Left | MouseButton::Middle | MouseButton::Right
        ),
        MouseAction::Wheel => matches!(
            button,
            MouseButton::WheelUp
                | MouseButton::WheelDown
                | MouseButton::WheelLeft
                | MouseButton::WheelRight
        ),
    }
}

fn reports_event(mode: MouseMode, action: MouseAction, button: MouseButton) -> bool {
    match mode {
        MouseMode::None => false,
        MouseMode::Press => matches!(action, MouseAction::Press),
        MouseMode::PressRelease => !matches!(action, MouseAction::Motion),
        MouseMode::ButtonMotion => match action {
            MouseAction::Motion => !matches!(button, MouseButton::None),
            _ => true,
        },
        MouseMode::AnyMotion => true,
    }
}

fn mouse_code(action: MouseAction, button: MouseButton, encoding: MouseEncoding) -> Option<u8> {
    let base = match action {
        MouseAction::Press => button_index(button)?,
        MouseAction::Release => match encoding {
            MouseEncoding::Sgr => button_index(button)?,
            MouseEncoding::Legacy | MouseEncoding::Utf8 => 3,
        },
        MouseAction::Wheel => match button {
            MouseButton::WheelUp => 64,
            MouseButton::WheelDown => 65,
            MouseButton::WheelLeft => 66,
            MouseButton::WheelRight => 67,
            _ => return None,
        },
        MouseAction::Motion => match button {
            MouseButton::None => 3,
            other => button_index(other)?,
        },
    };
    let motion = if matches!(action, MouseAction::Motion) {
        32
    } else {
        0
    };
    Some(base.saturating_add(motion))
}

fn button_index(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

fn modifiers_bits(request: &MouseRequest) -> u32 {
    request.modifiers().mouse_bits()
}

fn encode_mouse_event(
    encoding: MouseEncoding,
    request: &MouseRequest,
    code: u8,
    bits: u32,
) -> Result<Vec<u8>, EmulatorError> {
    match encoding {
        MouseEncoding::Sgr => Ok(encode_sgr_mouse(request, code, bits)),
        MouseEncoding::Legacy => encode_legacy_mouse(request, code, bits, false),
        MouseEncoding::Utf8 => encode_legacy_mouse(request, code, bits, true),
    }
}

fn encode_sgr_mouse(request: &MouseRequest, code: u8, bits: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"\x1b[<");
    push_decimal(&mut out, u32::from(code).saturating_add(bits));
    out.push(b';');
    push_decimal(&mut out, request.col().saturating_add(1));
    out.push(b';');
    push_decimal(&mut out, request.row().saturating_add(1));
    out.push(if matches!(request.action(), MouseAction::Release) {
        b'm'
    } else {
        b'M'
    });
    out
}

fn encode_legacy_mouse(
    request: &MouseRequest,
    code: u8,
    bits: u32,
    utf8: bool,
) -> Result<Vec<u8>, EmulatorError> {
    let cb = u32::from(code).saturating_add(bits).saturating_add(32);
    let cx = request.col().saturating_add(1).saturating_add(32);
    let cy = request.row().saturating_add(1).saturating_add(32);
    let mut out = Vec::with_capacity(6);
    out.extend_from_slice(b"\x1b[M");
    if utf8 {
        for value in [cb, cx, cy] {
            let scalar = char::from_u32(value).ok_or(EmulatorError::BadRequest)?;
            let mut buffer = [0_u8; 4];
            out.extend_from_slice(scalar.encode_utf8(&mut buffer).as_bytes());
        }
    } else {
        for value in [cb, cx, cy] {
            out.push(u8::try_from(value).map_err(|_| EmulatorError::BadRequest)?);
        }
    }
    Ok(out)
}
