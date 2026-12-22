//! Visible chrome chord labels for the running platform (`IN-24`).

use super::chord_config::ChordFallbackConfig;
use super::terminal_input::ChromeChord;

/// The label of `chord`: macOS glyphs on macOS, the configured fallback
/// (`Ctrl+Shift+K`) elsewhere. Pane-focus chords use `Alt` on every
/// non-macOS platform, whatever the fallback (`IN-1`).
pub(crate) fn chord_label(
    chord: ChromeChord,
    macos: bool,
    fallback: &ChordFallbackConfig,
) -> String {
    let unmodified = |glyph: &str, key: &str| {
        if macos {
            format!("⌘{glyph}")
        } else {
            format!("{}+{key}", fallback.unmodified().label())
        }
    };
    let shifted = |glyph: &str, key: &str| {
        if macos {
            format!("⌘⇧{glyph}")
        } else {
            format!("{}+{key}", fallback.shifted().label())
        }
    };
    let focus = |glyph: &str, key: &str| {
        if macos {
            format!("⌥{glyph}")
        } else {
            format!("Alt+{key}")
        }
    };
    match chord {
        ChromeChord::CommandPalette => unmodified("K", "K"),
        ChromeChord::SelectWorkerSlot(index) => {
            let slot = index.saturating_add(1).to_string();
            unmodified(&slot, &slot)
        }
        ChromeChord::ToggleSidebar => unmodified("B", "B"),
        ChromeChord::Settings => unmodified(",", ","),
        ChromeChord::NewTab => unmodified("T", "T"),
        ChromeChord::NewSession => shifted("T", "T"),
        ChromeChord::SplitRight => unmodified("D", "D"),
        ChromeChord::SplitDown => shifted("D", "D"),
        ChromeChord::FocusPrevPane => focus("←", "Left"),
        ChromeChord::FocusNextPane => focus("→", "Right"),
        ChromeChord::ClosePane => unmodified("W", "W"),
        ChromeChord::ForceKillTab => shifted("W", "W"),
        ChromeChord::ZoomPane => shifted("↵", "Enter"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::chord_config::FallbackModifiers;

    /// Each chord with its macOS, default fallback, and `Ctrl+Alt` /
    /// `Alt+Shift` fallback labels.
    fn cases() -> [(ChromeChord, &'static str, &'static str, &'static str); 13] {
        [
            (
                ChromeChord::CommandPalette,
                "⌘K",
                "Ctrl+Shift+K",
                "Ctrl+Alt+K",
            ),
            (
                ChromeChord::SelectWorkerSlot(0),
                "⌘1",
                "Ctrl+Shift+1",
                "Ctrl+Alt+1",
            ),
            (
                ChromeChord::ToggleSidebar,
                "⌘B",
                "Ctrl+Shift+B",
                "Ctrl+Alt+B",
            ),
            (ChromeChord::Settings, "⌘,", "Ctrl+Shift+,", "Ctrl+Alt+,"),
            (ChromeChord::NewTab, "⌘T", "Ctrl+Shift+T", "Ctrl+Alt+T"),
            (
                ChromeChord::NewSession,
                "⌘⇧T",
                "Ctrl+Alt+Shift+T",
                "Alt+Shift+T",
            ),
            (ChromeChord::SplitRight, "⌘D", "Ctrl+Shift+D", "Ctrl+Alt+D"),
            (
                ChromeChord::SplitDown,
                "⌘⇧D",
                "Ctrl+Alt+Shift+D",
                "Alt+Shift+D",
            ),
            (ChromeChord::FocusPrevPane, "⌥←", "Alt+Left", "Alt+Left"),
            (ChromeChord::FocusNextPane, "⌥→", "Alt+Right", "Alt+Right"),
            (ChromeChord::ClosePane, "⌘W", "Ctrl+Shift+W", "Ctrl+Alt+W"),
            (
                ChromeChord::ForceKillTab,
                "⌘⇧W",
                "Ctrl+Alt+Shift+W",
                "Alt+Shift+W",
            ),
            (
                ChromeChord::ZoomPane,
                "⌘⇧↵",
                "Ctrl+Alt+Shift+Enter",
                "Alt+Shift+Enter",
            ),
        ]
    }

    #[test]
    fn labels_name_the_binding_of_the_running_platform_in_24() {
        let default = ChordFallbackConfig::default();
        let custom =
            ChordFallbackConfig::try_new(FallbackModifiers::CTRL_ALT, FallbackModifiers::ALT_SHIFT)
                .expect("distinct tiers");
        for (chord, mac, linux, configured) in cases() {
            assert_eq!(chord_label(chord, true, &custom), mac, "case={chord:?} mac");
            assert_eq!(chord_label(chord, false, &default), linux, "case={chord:?}");
            assert_eq!(
                chord_label(chord, false, &custom),
                configured,
                "case={chord:?} custom"
            );
        }
    }
}
