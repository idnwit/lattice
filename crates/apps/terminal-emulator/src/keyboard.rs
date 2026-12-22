//! Kitty keyboard protocol flags and the per-screen flag stack (TE-8 to TE-13, TE-26).

use std::collections::VecDeque;

use crate::bounds::MAX_KEYBOARD_STACK;

/// Disambiguate escape codes, the one flag this emulator implements; the
/// others are never stored.
const SUPPORTED: u8 = 1;

/// A set of supported progressive enhancement flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyFlags(u8);

impl KeyFlags {
    /// Keeps the supported bits of one escape sequence parameter.
    fn from_param(value: u16) -> Self {
        let low = value.to_le_bytes()[0];
        Self(low & SUPPORTED)
    }

    /// Protocol bit value, as reported to the program.
    pub(crate) fn bits(self) -> u8 {
        self.0
    }

    /// True while keys keep their legacy encoding.
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// How `CSI = flags ; mode u` combines `flags` with the active ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlagUpdate {
    Replace,
    Add,
    Remove,
}

/// Active flags and saved entries of one screen.
#[derive(Clone, Debug, Default)]
pub(crate) struct Keyboard {
    active: KeyFlags,
    saved: VecDeque<KeyFlags>,
}

impl Keyboard {
    pub(crate) fn flags(&self) -> KeyFlags {
        self.active
    }

    pub(crate) fn update(&mut self, value: u16, update: FlagUpdate) {
        let given = KeyFlags::from_param(value).0;
        self.active.0 = match update {
            FlagUpdate::Replace => given,
            FlagUpdate::Add => self.active.0 | given,
            FlagUpdate::Remove => self.active.0 & !given,
        };
    }

    /// Saves the active flags, dropping the oldest entry of a full stack.
    pub(crate) fn push(&mut self, value: u16) {
        if self.saved.len() >= MAX_KEYBOARD_STACK {
            self.saved.pop_front();
        }
        self.saved.push_back(self.active);
        self.active = KeyFlags::from_param(value);
    }

    /// Restores `count` saved entries; past the first one the flags are empty.
    pub(crate) fn pop(&mut self, count: usize) {
        // One step past a full stack already reaches the empty state.
        for _ in 0..count.min(MAX_KEYBOARD_STACK + 1) {
            self.active = self.saved.pop_back().unwrap_or_default();
        }
    }
}
