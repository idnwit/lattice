//! Validated, collision-free non-Super fallback chord configuration (`IN-3`).

use std::fmt;

use gpui::{Context, Modifiers};

use super::DeckView;

/// Validation error for [`FallbackModifiers`] and [`ChordFallbackConfig`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChordFallbackError {
    /// No modifier key was selected.
    EmptyModifiers,
    /// Bare `Ctrl` is reserved for terminal input (`IN-20`).
    BareControlForbidden,
    /// A single `Alt` or `Shift` modifier collides with text or terminal input.
    SingleModifierForbidden,
    /// Unmodified (`⌘*`) and shifted (`⌘⇧*`) fallbacks must be distinct.
    CollidingTiers,
}

impl ChordFallbackError {
    /// Stable error code for logs and surfaces.
    pub const fn code(self) -> &'static str {
        match self {
            Self::EmptyModifiers => "chord_fallback.empty_modifiers",
            Self::BareControlForbidden => "chord_fallback.bare_control_forbidden",
            Self::SingleModifierForbidden => "chord_fallback.single_modifier_forbidden",
            Self::CollidingTiers => "chord_fallback.colliding_tiers",
        }
    }
}

impl fmt::Display for ChordFallbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyModifiers => f.write_str("fallback chord requires modifiers"),
            Self::BareControlForbidden => {
                f.write_str("bare Ctrl is reserved for terminal input (IN-20)")
            }
            Self::SingleModifierForbidden => {
                f.write_str("single-modifier fallbacks collide with terminal or text input")
            }
            Self::CollidingTiers => {
                f.write_str("unmodified and shifted fallback modifiers must be distinct")
            }
        }
    }
}

impl std::error::Error for ChordFallbackError {}

/// Modifier combination for one non-Super fallback chord tier (`IN-3`).
///
/// Requires at least two modifiers from `{Ctrl, Alt, Shift}` so fallbacks
/// never collide with bare keys, bare `Ctrl+*` terminal bindings (`IN-20`),
/// or `Alt+Arrow` pane-focus chords (`IN-1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FallbackModifiers {
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl FallbackModifiers {
    /// `Ctrl+Shift` — default fallback for unmodified `⌘*` chrome chords.
    pub const CTRL_SHIFT: Self = Self {
        ctrl: true,
        alt: false,
        shift: true,
    };

    /// `Ctrl+Alt+Shift` — default fallback for shifted `⌘⇧*` chrome chords.
    pub const CTRL_ALT_SHIFT: Self = Self {
        ctrl: true,
        alt: true,
        shift: true,
    };

    /// `Ctrl+Alt` — alternative two-modifier fallback.
    pub const CTRL_ALT: Self = Self {
        ctrl: true,
        alt: true,
        shift: false,
    };

    /// `Alt+Shift` — alternative two-modifier fallback.
    pub const ALT_SHIFT: Self = Self {
        ctrl: false,
        alt: true,
        shift: true,
    };

    /// All valid preset combinations in display order.
    pub(crate) const PRESETS: [Self; 4] = [
        Self::CTRL_SHIFT,
        Self::CTRL_ALT,
        Self::ALT_SHIFT,
        Self::CTRL_ALT_SHIFT,
    ];

    /// Validates and constructs a fallback modifier combination.
    pub fn try_new(ctrl: bool, alt: bool, shift: bool) -> Result<Self, ChordFallbackError> {
        if !ctrl && !alt && !shift {
            return Err(ChordFallbackError::EmptyModifiers);
        }
        if ctrl && !alt && !shift {
            return Err(ChordFallbackError::BareControlForbidden);
        }
        if u8::from(ctrl) + u8::from(alt) + u8::from(shift) < 2 {
            return Err(ChordFallbackError::SingleModifierForbidden);
        }
        Ok(Self { ctrl, alt, shift })
    }

    /// Whether `Ctrl` is required.
    pub const fn ctrl(self) -> bool {
        self.ctrl
    }

    /// Whether `Alt` is required.
    pub const fn alt(self) -> bool {
        self.alt
    }

    /// Whether `Shift` is required.
    pub const fn shift(self) -> bool {
        self.shift
    }

    /// Human-readable modifier label.
    pub const fn label(self) -> &'static str {
        match (self.ctrl, self.alt, self.shift) {
            (true, false, true) => "Ctrl+Shift",
            (true, true, true) => "Ctrl+Alt+Shift",
            (true, true, false) => "Ctrl+Alt",
            (false, true, true) => "Alt+Shift",
            _ => "Custom",
        }
    }

    /// Stable debug-selector slug.
    pub(crate) const fn slug(self) -> &'static str {
        match (self.ctrl, self.alt, self.shift) {
            (true, false, true) => "ctrl-shift",
            (true, true, true) => "ctrl-alt-shift",
            (true, true, false) => "ctrl-alt",
            (false, true, true) => "alt-shift",
            _ => "custom",
        }
    }

    pub(crate) fn matches(self, modifiers: &Modifiers) -> bool {
        !modifiers.platform
            && !modifiers.function
            && modifiers.control == self.ctrl
            && modifiers.alt == self.alt
            && modifiers.shift == self.shift
    }
}

impl fmt::Display for FallbackModifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Collision-free fallback chord configuration for Linux and Windows (`IN-3`).
///
/// Defaults to `Ctrl+Shift` for unmodified `⌘*` chords and `Ctrl+Alt+Shift`
/// for `⌘⇧*` chords so `ClosePane` (`⌘W`) and `ForceKillTab` (`⌘⇧W`), as well
/// as `NewTab`/`NewSession` (`T`) and `SplitRight`/`SplitDown` (`D`), never
/// collide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChordFallbackConfig {
    unmodified: FallbackModifiers,
    shifted: FallbackModifiers,
}

impl Default for ChordFallbackConfig {
    fn default() -> Self {
        Self {
            unmodified: FallbackModifiers::CTRL_SHIFT,
            shifted: FallbackModifiers::CTRL_ALT_SHIFT,
        }
    }
}

impl ChordFallbackConfig {
    /// Validates that `unmodified` and `shifted` fallback tiers do not collide.
    pub fn try_new(
        unmodified: FallbackModifiers,
        shifted: FallbackModifiers,
    ) -> Result<Self, ChordFallbackError> {
        if unmodified == shifted {
            return Err(ChordFallbackError::CollidingTiers);
        }
        Ok(Self {
            unmodified,
            shifted,
        })
    }

    /// Fallback modifiers for unmodified `⌘*` chords.
    pub const fn unmodified(self) -> FallbackModifiers {
        self.unmodified
    }

    /// Fallback modifiers for shifted `⌘⇧*` chords.
    pub const fn shifted(self) -> FallbackModifiers {
        self.shifted
    }

    /// Returns a copy with `unmodified` updated, validating against collisions.
    pub fn with_unmodified(
        self,
        unmodified: FallbackModifiers,
    ) -> Result<Self, ChordFallbackError> {
        Self::try_new(unmodified, self.shifted)
    }

    /// Returns a copy with `shifted` updated, validating against collisions.
    pub fn with_shifted(self, shifted: FallbackModifiers) -> Result<Self, ChordFallbackError> {
        Self::try_new(self.unmodified, shifted)
    }
}

impl DeckView {
    /// Active non-Super chord fallback configuration (`IN-3`).
    pub fn chord_fallback(&self) -> ChordFallbackConfig {
        self.chord_fallback
    }

    /// Replaces the non-Super chord fallback configuration and redraws.
    pub fn set_chord_fallback(&mut self, config: ChordFallbackConfig, cx: &mut Context<Self>) {
        if self.chord_fallback != config {
            self.chord_fallback = config;
            cx.notify();
        }
    }

    pub(crate) fn set_chord_fallback_unmodified(
        &mut self,
        unmodified: FallbackModifiers,
        cx: &mut Context<Self>,
    ) {
        if let Ok(next) = self.chord_fallback.with_unmodified(unmodified) {
            self.set_chord_fallback(next, cx);
        }
    }

    pub(crate) fn set_chord_fallback_shifted(
        &mut self,
        shifted: FallbackModifiers,
        cx: &mut Context<Self>,
    ) {
        if let Ok(next) = self.chord_fallback.with_shifted(shifted) {
            self.set_chord_fallback(next, cx);
        }
    }

    pub(crate) fn reset_chord_fallback(&mut self, cx: &mut Context<Self>) {
        self.set_chord_fallback(ChordFallbackConfig::default(), cx);
    }
}
