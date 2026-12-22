use lattice_input_events::KeyName;

use crate::error::EmulatorError;
use crate::input::{KeyAction, KeyRequest, Modifiers};
use crate::keyboard::KeyFlags;
use crate::modes::Modes;

pub(crate) fn encode_key(
    modes: &Modes,
    flags: KeyFlags,
    request: &KeyRequest,
) -> Result<Vec<u8>, EmulatorError> {
    if let KeyName::Character(text) = request.name() {
        single_scalar(text)?;
    }
    match request.action() {
        KeyAction::Release => Ok(Vec::new()),
        KeyAction::Press | KeyAction::Repeat => {
            match escape_code_key(flags, request.name(), request.modifiers())? {
                Some(bytes) => Ok(bytes),
                None => encode_press(modes, request.name(), request.modifiers()),
            }
        }
    }
}

/// `CSI code ; mods` form of a key under the keyboard protocol, or `None` when
/// the key keeps its legacy bytes (TE-15 to TE-22, TE-27).
fn escape_code_key(
    flags: KeyFlags,
    name: &KeyName,
    modifiers: Modifiers,
) -> Result<Option<Vec<u8>>, EmulatorError> {
    if flags.is_empty() {
        return Ok(None);
    }
    let chorded = modifiers.ctrl() || modifiers.alt_or_meta();
    let modified = chorded || modifiers.shift();
    let (code, last) = match name {
        KeyName::Character(text) if chorded => {
            let scalar = single_scalar(text)?;
            let code = u32::from(scalar.to_lowercase().next().unwrap_or(scalar));
            (code, b'u')
        }
        KeyName::Escape => (27, b'u'),
        KeyName::Enter if modified => (13, b'u'),
        KeyName::Tab if modified => (9, b'u'),
        KeyName::Backspace if modified => (127, b'u'),
        // `CSI 1 ; mods R` would read as a cursor position report.
        KeyName::F3 if modified => (13, b'~'),
        _ => return Ok(None),
    };
    Ok(Some(protocol_sequence(code, modifiers, last)))
}

fn protocol_sequence(code: u32, modifiers: Modifiers, last: u8) -> Vec<u8> {
    let extra = modifiers.kitty_extra();
    let mut out = b"\x1b[".to_vec();
    push_decimal(&mut out, code);
    if extra != 0 {
        out.push(b';');
        push_decimal(&mut out, u32::from(extra).saturating_add(1));
    }
    out.push(last);
    out
}

fn encode_press(
    modes: &Modes,
    name: &KeyName,
    modifiers: Modifiers,
) -> Result<Vec<u8>, EmulatorError> {
    if let KeyName::Character(text) = name {
        let scalar = single_scalar(text)?;
        return Ok(encode_character(scalar, modifiers));
    }
    if let Some(final_byte) = cursor_final(name) {
        return Ok(cursor_sequence(
            final_byte,
            modes.application_cursor,
            modifiers,
        ));
    }
    if let Some(bytes) = function_key(name, modifiers) {
        return Ok(bytes);
    }
    Ok(match name {
        KeyName::Enter => prefix_alt(b"\r", modifiers),
        KeyName::Escape => prefix_alt(b"\x1b", modifiers),
        KeyName::Tab => encode_tab(modifiers),
        KeyName::Backspace => encode_backspace(modes, modifiers),
        KeyName::Delete => tilde_sequence(3, modifiers),
        KeyName::PageUp => tilde_sequence(5, modifiers),
        KeyName::PageDown => tilde_sequence(6, modifiers),
        _ => Vec::new(),
    })
}

fn single_scalar(text: &str) -> Result<char, EmulatorError> {
    let mut chars = text.chars();
    let Some(scalar) = chars.next() else {
        return Err(EmulatorError::BadRequest);
    };
    if chars.next().is_some() {
        return Err(EmulatorError::BadRequest);
    }
    Ok(scalar)
}

fn encode_character(scalar: char, modifiers: Modifiers) -> Vec<u8> {
    let mut out = Vec::new();
    if modifiers.alt_or_meta() {
        out.push(0x1b);
    }
    if modifiers.ctrl()
        && let Some(byte) = control_byte(scalar)
    {
        out.push(byte);
        return out;
    }
    let mut buffer = [0_u8; 4];
    out.extend_from_slice(scalar.encode_utf8(&mut buffer).as_bytes());
    out
}

fn control_byte(scalar: char) -> Option<u8> {
    if !scalar.is_ascii() {
        return None;
    }
    let byte = u8::try_from(scalar).ok()?;
    match byte {
        b'@'..=b'_' => Some(byte & 0x1f),
        b'a'..=b'z' => Some(byte.saturating_sub(b'a').saturating_add(1)),
        b' ' | b'2' => Some(0),
        // Ctrl+3 to Ctrl+7 are ESC to US (TE-24).
        b'3'..=b'7' => Some(byte.saturating_sub(b'3').saturating_add(0x1b)),
        b'/' => Some(0x1f),
        b'?' | b'8' => Some(0x7f),
        _ => None,
    }
}

fn prefix_alt(bytes: &[u8], modifiers: Modifiers) -> Vec<u8> {
    if modifiers.alt_or_meta() {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        out.push(0x1b);
        out.extend_from_slice(bytes);
        out
    } else {
        bytes.to_vec()
    }
}

fn encode_tab(modifiers: Modifiers) -> Vec<u8> {
    if modifiers.shift() {
        b"\x1b[Z".to_vec()
    } else {
        prefix_alt(b"\t", modifiers)
    }
}

fn encode_backspace(modes: &Modes, modifiers: Modifiers) -> Vec<u8> {
    let base = if modes.backspace_sends_bs || modifiers.ctrl() {
        0x08
    } else {
        0x7f
    };
    if modifiers.alt_or_meta() {
        vec![0x1b, base]
    } else {
        vec![base]
    }
}

fn cursor_final(name: &KeyName) -> Option<u8> {
    match name {
        KeyName::ArrowUp => Some(b'A'),
        KeyName::ArrowDown => Some(b'B'),
        KeyName::ArrowRight => Some(b'C'),
        KeyName::ArrowLeft => Some(b'D'),
        KeyName::Home => Some(b'H'),
        KeyName::End => Some(b'F'),
        _ => None,
    }
}

fn cursor_sequence(final_byte: u8, application: bool, modifiers: Modifiers) -> Vec<u8> {
    let extra = modifiers.xterm_extra();
    let mut out = Vec::new();
    out.push(0x1b);
    if extra == 0 {
        out.push(if application { b'O' } else { b'[' });
        out.push(final_byte);
        return out;
    }
    out.push(b'[');
    push_decimal(&mut out, 1);
    out.push(b';');
    push_decimal(&mut out, u32::from(extra).saturating_add(1));
    out.push(final_byte);
    out
}

enum FunctionKey {
    Ss3(u8),
    Tilde(u8),
}

fn function_key(name: &KeyName, modifiers: Modifiers) -> Option<Vec<u8>> {
    let key = match name {
        KeyName::F1 => FunctionKey::Ss3(b'P'),
        KeyName::F2 => FunctionKey::Ss3(b'Q'),
        KeyName::F3 => FunctionKey::Ss3(b'R'),
        KeyName::F4 => FunctionKey::Ss3(b'S'),
        KeyName::F5 => FunctionKey::Tilde(15),
        KeyName::F6 => FunctionKey::Tilde(17),
        KeyName::F7 => FunctionKey::Tilde(18),
        KeyName::F8 => FunctionKey::Tilde(19),
        KeyName::F9 => FunctionKey::Tilde(20),
        KeyName::F10 => FunctionKey::Tilde(21),
        KeyName::F11 => FunctionKey::Tilde(23),
        KeyName::F12 => FunctionKey::Tilde(24),
        _ => return None,
    };
    Some(match key {
        FunctionKey::Ss3(final_byte) => cursor_sequence(final_byte, true, modifiers),
        FunctionKey::Tilde(code) => tilde_sequence(u32::from(code), modifiers),
    })
}

fn tilde_sequence(code: u32, modifiers: Modifiers) -> Vec<u8> {
    let extra = modifiers.xterm_extra();
    let mut out = Vec::new();
    out.extend_from_slice(b"\x1b[");
    push_decimal(&mut out, code);
    if extra != 0 {
        out.push(b';');
        push_decimal(&mut out, u32::from(extra).saturating_add(1));
    }
    out.push(b'~');
    out
}

pub(crate) fn push_decimal(out: &mut Vec<u8>, value: u32) {
    let text = value.to_string();
    out.extend_from_slice(text.as_bytes());
}
