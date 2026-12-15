//! Unicode 15.1 properties used by the monospace cell model.

use std::cmp::Ordering;

use crate::unicode_tables::UNICODE_PROPS;

/// Grapheme cluster break property value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gcb {
    /// Any other scalar.
    Other,
    /// Carriage return.
    Cr,
    /// Line feed.
    Lf,
    /// Control character.
    Control,
    /// Extend.
    Extend,
    /// Zero-width joiner.
    Zwj,
    /// Regional indicator.
    RegionalIndicator,
    /// Prepend.
    Prepend,
    /// Spacing mark.
    SpacingMark,
    /// Hangul leading consonant.
    L,
    /// Hangul vowel.
    V,
    /// Hangul trailing consonant.
    T,
    /// Hangul LV syllable.
    Lv,
    /// Hangul LVT syllable.
    Lvt,
}

/// Indic conjunct break property value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Incb {
    /// No conjunct class.
    None,
    /// Consonant.
    Consonant,
    /// Extend.
    Extend,
    /// Linker.
    Linker,
}

/// Properties of one Unicode scalar under the 15.1 cell model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Props {
    pub(crate) gcb: Gcb,
    pub(crate) incb: Incb,
    pub(crate) wide: bool,
    pub(crate) emoji_presentation: bool,
    pub(crate) extended_pictographic: bool,
    pub(crate) zero_width: bool,
    pub(crate) control: bool,
}

const GCB_MASK: u16 = 0x000F;
const INCB_SHIFT: u32 = 4;
const WIDE_BIT: u16 = 1 << 6;
const EMOJI_PRESENTATION_BIT: u16 = 1 << 7;
const EXTENDED_PICTOGRAPHIC_BIT: u16 = 1 << 8;
const ZERO_WIDTH_BIT: u16 = 1 << 9;
const CONTROL_BIT: u16 = 1 << 10;
const HANGUL_SYLLABLE_START: u32 = 0xAC00;
const HANGUL_SYLLABLE_END: u32 = 0xD7A3;
const HANGUL_TRAILING_COUNT: u32 = 28;

/// Returns the cell-model properties of `scalar`.
pub(crate) fn props(scalar: char) -> Props {
    let cp = u32::from(scalar);
    let flags = lookup(cp);
    let raw_gcb = gcb_from(flags & GCB_MASK, cp);
    let zero_width = flags & ZERO_WIDTH_BIT != 0;
    // VT-46: zero-width scalars attach to the preceding cluster instead of
    // breaking before or after it. Any zero-width scalar not already joining
    // (raw Other, Control, or Prepend) becomes Extend.
    let gcb = if zero_width && matches!(raw_gcb, Gcb::Other | Gcb::Control | Gcb::Prepend) {
        Gcb::Extend
    } else {
        raw_gcb
    };
    Props {
        gcb,
        incb: incb_from((flags >> INCB_SHIFT) & 0x3),
        wide: flags & WIDE_BIT != 0,
        emoji_presentation: flags & EMOJI_PRESENTATION_BIT != 0,
        extended_pictographic: flags & EXTENDED_PICTOGRAPHIC_BIT != 0,
        zero_width,
        control: flags & CONTROL_BIT != 0,
    }
}

fn gcb_from(bits: u16, cp: u32) -> Gcb {
    match bits {
        1 => Gcb::Cr,
        2 => Gcb::Lf,
        3 => Gcb::Control,
        4 => Gcb::Extend,
        5 => Gcb::Zwj,
        6 => Gcb::RegionalIndicator,
        7 => Gcb::Prepend,
        8 => Gcb::SpacingMark,
        9 => Gcb::L,
        10 => Gcb::V,
        11 => Gcb::T,
        12 => Gcb::Lv,
        13 => Gcb::Lvt,
        _ if matches!(cp, HANGUL_SYLLABLE_START..=HANGUL_SYLLABLE_END) => {
            if cp
                .checked_sub(HANGUL_SYLLABLE_START)
                .is_some_and(|offset| offset % HANGUL_TRAILING_COUNT == 0)
            {
                Gcb::Lv
            } else {
                Gcb::Lvt
            }
        }
        _ => Gcb::Other,
    }
}

fn incb_from(bits: u16) -> Incb {
    match bits {
        1 => Incb::Consonant,
        2 => Incb::Extend,
        3 => Incb::Linker,
        _ => Incb::None,
    }
}

fn lookup(cp: u32) -> u16 {
    let found = UNICODE_PROPS.binary_search_by(|&(start, end, _)| {
        if cp < start {
            Ordering::Greater
        } else if cp > end {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    });
    match found {
        Ok(index) => UNICODE_PROPS.get(index).map_or(0, |&(_, _, flags)| flags),
        Err(_) => 0,
    }
}
