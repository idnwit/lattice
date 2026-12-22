//! Scroll position over row identities (TV-1 to TV-3, TV-7 to TV-13).

use super::routing::Scroll;

/// The identities the committed state holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub(super) oldest_seq: u64,
    pub(super) next_seq: u64,
    pub(super) alternate: bool,
}

impl Frame {
    /// Identity of the first live row (TV-2, TV-3).
    pub(super) const fn first_live(self) -> u64 {
        if self.alternate { 0 } else { self.next_seq }
    }
}

/// Where one viewer looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Position {
    /// The committed screen.
    #[default]
    Live,
    /// Fixed rows starting at `top`; `left_at` is `next_seq` when the viewer
    /// left the live screen.
    Scrolled { top: u64, left_at: u64 },
}

impl Position {
    /// Identity of the first shown row.
    pub(super) const fn top(self, frame: Frame) -> u64 {
        match self {
            Self::Live => frame.first_live(),
            Self::Scrolled { top, .. } => top,
        }
    }

    /// Applies a scroll request; the alternate screen never scrolls.
    pub(super) fn scrolled(self, scroll: Scroll, frame: Frame) -> Self {
        if frame.alternate {
            return Self::Live;
        }
        let top = self.top(frame);
        let target = match scroll {
            Scroll::Up(rows) => top.saturating_sub(rows),
            Scroll::Down(rows) => top.saturating_add(rows),
            Scroll::Oldest => frame.oldest_seq,
            Scroll::Live => frame.next_seq,
        };
        let left_at = match self {
            Self::Live => frame.next_seq,
            Self::Scrolled { left_at, .. } => left_at,
        };
        Self::Scrolled {
            top: target,
            left_at,
        }
        .clamped(frame)
    }

    /// Moves a trimmed position to `oldest_seq` (TV-12) and returns to live at
    /// the first live row (TV-7, TV-8).
    pub(super) fn clamped(self, frame: Frame) -> Self {
        let Self::Scrolled { top, left_at } = self else {
            return Self::Live;
        };
        let top = top.max(frame.oldest_seq);
        if frame.alternate || top >= frame.next_seq {
            return Self::Live;
        }
        Self::Scrolled { top, left_at }
    }

    /// Rows between the first shown row and the first live row.
    pub(super) fn scrolled_rows(self, frame: Frame) -> u32 {
        saturate(frame.first_live().saturating_sub(self.top(frame)))
    }

    /// Rows appended since the viewer left the live screen.
    pub(super) fn new_rows(self, frame: Frame) -> u32 {
        match self {
            Self::Live => 0,
            Self::Scrolled { left_at, .. } => saturate(frame.next_seq.saturating_sub(left_at)),
        }
    }
}

fn saturate(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
