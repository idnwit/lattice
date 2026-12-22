//! What an input method still holds of a composition the deck dropped on its
//! own (`13-input-methods.md` IME-25 to IME-27). GPUI offers no reset, so its
//! later updates are told apart by their text.

/// The text the input method holds that must not reach a target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stale {
    old: String,
}

impl Stale {
    #[cfg(test)]
    pub(crate) fn new(old: &str) -> Self {
        Self {
            old: old.to_owned(),
        }
    }

    /// The input method holds what was `held` already, then `composed`.
    pub(crate) fn dropped(held: Option<Self>, composed: &str) -> Self {
        let mut old = held.map(|held| held.old).unwrap_or_default();
        old.push_str(composed);
        Self { old }
    }

    /// The part of one composing update that belongs to the target, and what
    /// stays stale.
    ///
    /// Only an exact old prefix is hidden. Any other text, a rewrite of the old
    /// one included, is shown whole: leftover text is seen underlined before it
    /// commits, while hidden text would be lost.
    pub(crate) fn update(self, text: &str) -> (Option<Self>, String) {
        match text.strip_prefix(&self.old) {
            Some(typed) => (Some(self), typed.to_owned()),
            None => (None, text.to_owned()),
        }
    }

    /// The part of a commit that belongs to the target; a commit ends what
    /// the input method holds.
    pub(crate) fn commit(self, text: &str) -> String {
        text.strip_prefix(&self.old).unwrap_or(text).to_owned()
    }
}

#[cfg(test)]
#[path = "stale_tests.rs"]
mod tests;
