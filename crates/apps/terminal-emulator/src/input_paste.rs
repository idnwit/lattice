use lattice_input_events::IE_MAX_PASTE_BYTES;

use crate::error::EmulatorError;
use crate::modes::Modes;

pub(crate) fn encode_paste(modes: &Modes, text: &str) -> Result<Vec<u8>, EmulatorError> {
    if text.len() > IE_MAX_PASTE_BYTES {
        return Err(EmulatorError::BadRequest);
    }
    let sanitized = sanitize_paste(text);
    if sanitized.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if modes.bracketed_paste {
        out.extend_from_slice(b"\x1b[200~");
    }
    out.extend_from_slice(sanitized.as_bytes());
    if modes.bracketed_paste {
        out.extend_from_slice(b"\x1b[201~");
    }
    Ok(out)
}

fn sanitize_paste(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(scalar) = chars.next() {
        match scalar {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(scalar),
            scalar if is_paste_control(scalar) => {}
            scalar => out.push(scalar),
        }
    }
    out
}

fn is_paste_control(scalar: char) -> bool {
    matches!(
        scalar,
        '\u{0000}'..='\u{001f}' | '\u{007f}' | '\u{0080}'..='\u{009f}'
    )
}
