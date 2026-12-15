//! Monospace cell segmentation and width model, UAX #29 Unicode 15.1.

use crate::bounds::MAX_CELL_BYTES;
use crate::error::ViewTreeError;
use crate::unicode::{Gcb, Incb, Props, props};

/// Unicode version pinned by the monospace cell model (VT-44).
pub const CELL_MODEL_UNICODE_VERSION: (u8, u8, u8) = (15, 1, 0);

/// One monospace cell holding one extended grapheme cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell<'a> {
    text: &'a str,
    width: u8,
}

impl<'a> Cell<'a> {
    /// The cluster text of this cell.
    pub const fn text(&self) -> &'a str {
        self.text
    }

    /// Cell width: `1`, or `2` for wide and emoji-presentation clusters.
    pub const fn width(&self) -> u8 {
        self.width
    }
}

/// Segments `text` into monospace cells.
///
/// Control characters fail with [`ViewTreeError::ControlCharacter`]. A cell
/// over [`MAX_CELL_BYTES`] fails with the `cell-bytes` bound. Isolated
/// zero-width scalars with no preceding cluster are discarded.
///
/// # Errors
///
/// Returns the first invalid scalar or cell-size violation.
pub fn cells(text: &str) -> Result<Vec<Cell<'_>>, ViewTreeError> {
    let mut out = Vec::new();
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else {
        return Ok(out);
    };
    let first_props = checked_props(first)?;
    let mut state = SegmentState::new(first_props);
    let mut cluster_start = 0;
    let mut all_zero = first_props.zero_width;
    let mut wide = first_props.wide || first_props.emoji_presentation;
    for (index, scalar) in chars {
        let scalar_props = checked_props(scalar)?;
        if state.breaks_before(scalar_props) {
            push_cell(text, cluster_start, index, all_zero, wide, &mut out)?;
            cluster_start = index;
            state = SegmentState::new(scalar_props);
            all_zero = scalar_props.zero_width;
            wide = scalar_props.wide || scalar_props.emoji_presentation;
        } else {
            state.push(scalar_props);
            all_zero &= scalar_props.zero_width;
            wide |= scalar_props.wide || scalar_props.emoji_presentation;
        }
    }
    push_cell(text, cluster_start, text.len(), all_zero, wide, &mut out)?;
    Ok(out)
}

/// Grid width of `text`: the sum of its cluster widths (VT-51).
///
/// # Errors
///
/// Returns the same cell-model errors as [`cells`].
pub fn monospace_width(text: &str) -> Result<usize, ViewTreeError> {
    let mut total = 0_usize;
    for cell in cells(text)? {
        total = total.saturating_add(usize::from(cell.width()));
    }
    Ok(total)
}

fn checked_props(scalar: char) -> Result<Props, ViewTreeError> {
    let value = props(scalar);
    if value.control || matches!(value.gcb, Gcb::Control | Gcb::Cr | Gcb::Lf) {
        return Err(ViewTreeError::ControlCharacter);
    }
    Ok(value)
}

fn push_cell<'a>(
    text: &'a str,
    start: usize,
    end: usize,
    all_zero: bool,
    wide: bool,
    out: &mut Vec<Cell<'a>>,
) -> Result<(), ViewTreeError> {
    // VT-47: an isolated zero-width scalar occupies no cell.
    if all_zero {
        return Ok(());
    }
    let cluster = text.get(start..end).ok_or(ViewTreeError::Decode)?;
    if cluster.len() > MAX_CELL_BYTES {
        return Err(ViewTreeError::Bound { what: "cell-bytes" });
    }
    out.push(Cell {
        text: cluster,
        width: if wide { 2 } else { 1 },
    });
    Ok(())
}

#[derive(Clone, Copy)]
enum IncbSuffix {
    None,
    Consonant,
    Linker,
}

struct SegmentState {
    prev: Gcb,
    ep: u8,
    incb: IncbSuffix,
    ri_count: u32,
}

impl SegmentState {
    fn new(props: Props) -> Self {
        let mut state = Self {
            prev: Gcb::Other,
            ep: 0,
            incb: IncbSuffix::None,
            ri_count: 0,
        };
        state.push(props);
        state
    }

    fn push(&mut self, props: Props) {
        self.ep = match props {
            _ if props.extended_pictographic => 1,
            _ if props.gcb == Gcb::Extend => u8::from(self.ep == 1),
            _ if props.gcb == Gcb::Zwj && self.ep == 1 => 2,
            _ => 0,
        };
        self.incb = match props.incb {
            Incb::Consonant => IncbSuffix::Consonant,
            Incb::Linker => match self.incb {
                IncbSuffix::Consonant | IncbSuffix::Linker => IncbSuffix::Linker,
                IncbSuffix::None => IncbSuffix::None,
            },
            Incb::Extend => self.incb,
            Incb::None => IncbSuffix::None,
        };
        self.ri_count = if props.gcb == Gcb::RegionalIndicator {
            self.ri_count.saturating_add(1)
        } else {
            0
        };
        self.prev = props.gcb;
    }

    fn breaks_before(&self, props: Props) -> bool {
        if let Some(forced) = self.hard_break(props) {
            return forced;
        }
        !(self.hangul_join(props) || self.extend_join(props) || self.context_join(props))
    }

    fn hard_break(&self, props: Props) -> Option<bool> {
        if self.prev == Gcb::Cr && props.gcb == Gcb::Lf {
            return Some(false);
        }
        let prev_break = matches!(self.prev, Gcb::Control | Gcb::Cr | Gcb::Lf);
        let cur_break = matches!(props.gcb, Gcb::Control | Gcb::Cr | Gcb::Lf);
        (prev_break || cur_break).then_some(true)
    }

    fn hangul_join(&self, props: Props) -> bool {
        matches!(
            (self.prev, props.gcb),
            (Gcb::L, Gcb::L | Gcb::V | Gcb::Lv | Gcb::Lvt)
                | (Gcb::Lv | Gcb::V, Gcb::V | Gcb::T)
                | (Gcb::Lvt | Gcb::T, Gcb::T)
        )
    }

    fn extend_join(&self, props: Props) -> bool {
        matches!(props.gcb, Gcb::Extend | Gcb::Zwj | Gcb::SpacingMark) || self.prev == Gcb::Prepend
    }

    fn context_join(&self, props: Props) -> bool {
        let indic = props.incb == Incb::Consonant && matches!(self.incb, IncbSuffix::Linker);
        let emoji = props.extended_pictographic && self.ep == 2;
        let regional = props.gcb == Gcb::RegionalIndicator
            && self.prev == Gcb::RegionalIndicator
            && self.ri_count % 2 == 1;
        indic || emoji || regional
    }
}
