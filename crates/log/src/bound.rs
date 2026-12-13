//! The line bound: an oversized line keeps its shape, with field values cut short
//! (`docs/specs/operations/02-logs.md`, LG-19, LG-20).

use serde_json::{Map, Value};

/// Longest `target` kept when even empty field values leave a line over the bound.
const FALLBACK_TARGET_CHARS: usize = 64;

/// Returns `line` unchanged when it fits `max` bytes, else the same JSON object with every
/// string in `fields` cut to the longest common length that fits and `"truncated": true`.
pub(crate) fn bound_line(line: Vec<u8>, max: usize) -> Vec<u8> {
    if line.len() <= max {
        return line;
    }
    let mut object = match serde_json::from_slice::<Value>(&line) {
        Ok(Value::Object(object)) => object,
        // The JSON formatter always writes an object; keep the line bound regardless.
        _ => Map::new(),
    };
    object.insert("truncated".to_owned(), Value::Bool(true));
    let fields = match object.remove("fields") {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    let longest = fields.values().map(char_len).max().unwrap_or(0);
    if let Some(cap) = largest_fitting_cap(&object, &fields, longest, max) {
        return render(&object, &cut(&fields, cap));
    }
    if let Some(Value::String(target)) = object.get_mut("target") {
        *target = target.chars().take(FALLBACK_TARGET_CHARS).collect();
    }
    render(&object, &Map::new())
}

/// Binary search for the largest per-value length whose line fits `max`.
fn largest_fitting_cap(
    object: &Map<String, Value>,
    fields: &Map<String, Value>,
    longest: usize,
    max: usize,
) -> Option<usize> {
    let fits = |cap| render(object, &cut(fields, cap)).len() <= max;
    if !fits(0) {
        return None;
    }
    let (mut lo, mut hi) = (0, longest);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Some(lo)
}

fn char_len(value: &Value) -> usize {
    value.as_str().map_or(0, |s| s.chars().count())
}

fn cut(fields: &Map<String, Value>, cap: usize) -> Map<String, Value> {
    fields
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(s) => Value::String(s.chars().take(cap).collect()),
                other => other.clone(),
            };
            (key.clone(), value)
        })
        .collect()
}

fn render(object: &Map<String, Value>, fields: &Map<String, Value>) -> Vec<u8> {
    let mut object = object.clone();
    object.insert("fields".to_owned(), Value::Object(fields.clone()));
    let mut line = serde_json::to_vec(&Value::Object(object))
        .unwrap_or_else(|_| b"{\"truncated\":true}".to_vec());
    line.push(b'\n');
    line
}
