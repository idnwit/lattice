//! Copy of the terminal overlays (`docs/specs/ui/12-terminal-overlays.md`).

/// The new-rows button label (TO-2).
pub(crate) fn new_rows_label(rows: u32) -> String {
    let lines = if rows == 1 { "line" } else { "lines" };
    format!("↓ {rows} new {lines}")
}

/// The clipboard notice text (TO-6, TO-13).
pub(crate) fn copied_label(worker: &str, characters: usize) -> String {
    let unit = if characters == 1 {
        "character"
    } else {
        "characters"
    };
    format!("Copied from {worker} · {characters} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_2_and_to_13_count_one_or_many() {
        assert_eq!(new_rows_label(1), "↓ 1 new line", "case=one-line");
        assert_eq!(new_rows_label(24), "↓ 24 new lines", "case=lines");
        assert_eq!(
            copied_label("build-01", 1),
            "Copied from build-01 · 1 character",
            "case=one-character"
        );
        assert_eq!(
            copied_label("build-01", 78),
            "Copied from build-01 · 78 characters",
            "case=characters"
        );
    }
}
