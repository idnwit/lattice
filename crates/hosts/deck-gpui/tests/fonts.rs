//! The bundled OpenMono Nerd font bytes match the mono token family and keep
//! the single-cell 0.6em advance the terminal metrics assume.

use std::error::Error;
use std::sync::Arc;

use gpui::TextSystem;
use gpui_renderer_wgpu::CosmicTextSystem;
use lattice_deck_gpui::fonts::{BUNDLED_FONTS, FAMILY, font_data, register_fonts};
use lattice_deck_gpui::tokens::font;

type TestResult = Result<(), Box<dyn Error>>;

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

fn read_i16(data: &[u8], offset: usize) -> i16 {
    i16::from_be_bytes([data[offset], data[offset + 1]])
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let count = usize::from(read_u16(data, 4));
    for index in 0..count {
        let record = 12 + index * 16;
        if &data[record..record + 4] == tag {
            let offset = read_u32(data, record + 8) as usize;
            let length = read_u32(data, record + 12) as usize;
            return Some((offset, length));
        }
    }
    None
}

fn cmap_format_4(data: &[u8]) -> Option<usize> {
    let (cmap, _) = table(data, b"cmap")?;
    let count = usize::from(read_u16(data, cmap + 2));
    for index in 0..count {
        let record = cmap + 4 + index * 8;
        let platform = read_u16(data, record);
        let encoding = read_u16(data, record + 2);
        let offset = cmap + read_u32(data, record + 4) as usize;
        if platform == 3 && encoding == 1 && read_u16(data, offset) == 4 {
            return Some(offset);
        }
    }
    None
}

fn glyph_for(data: &[u8], ch: char) -> Option<u16> {
    let code = u32::from(ch);
    assert!(code <= 0xFFFF, "case=U+{code:04X} is BMP");
    let code = code as usize;
    let sub = cmap_format_4(data)?;
    let seg_count = usize::from(read_u16(data, sub + 6) / 2);
    let end_codes = sub + 14;
    let start_codes = end_codes + seg_count * 2 + 2;
    let deltas = start_codes + seg_count * 2;
    let range_offsets = deltas + seg_count * 2;
    for index in 0..seg_count {
        let end = usize::from(read_u16(data, end_codes + index * 2));
        let start = usize::from(read_u16(data, start_codes + index * 2));
        if start <= code && code <= end {
            let delta = i32::from(read_i16(data, deltas + index * 2));
            let range_offset = usize::from(read_u16(data, range_offsets + index * 2));
            if range_offset == 0 {
                return Some(((code as i32 + delta) & 0xFFFF) as u16);
            }
            let address = range_offsets + index * 2 + range_offset + (code - start) * 2;
            let glyph = read_u16(data, address);
            if glyph == 0 {
                return Some(0);
            }
            return Some(((i32::from(glyph) + delta) & 0xFFFF) as u16);
        }
    }
    Some(0)
}

fn advance(data: &[u8], glyph: u16) -> Option<u16> {
    let (hhea, _) = table(data, b"hhea")?;
    let count = usize::from(read_u16(data, hhea + 34));
    let (hmtx, _) = table(data, b"hmtx")?;
    let index = usize::from(glyph).min(count.checked_sub(1)?);
    Some(read_u16(data, hmtx + index * 4))
}

fn contains_utf16be(data: &[u8], needle: &str) -> bool {
    let encoded: Vec<u8> = needle.encode_utf16().flat_map(u16::to_be_bytes).collect();
    data.windows(encoded.len())
        .any(|window| window == encoded.as_slice())
}

#[test]
fn mono_token_family_is_bundled_open_mono_nerd() {
    assert_eq!(font::MONO, FAMILY, "case=token-family");
    assert_eq!(FAMILY, "OpenMono Nerd", "case=family");
    let bundled = font_data();
    assert_eq!(bundled.len(), BUNDLED_FONTS.len(), "case=font-count");
    assert_eq!(bundled.len(), 6, "case=font-count");
    for ((name, bytes), data) in BUNDLED_FONTS.iter().zip(&bundled) {
        assert!(!bytes.is_empty(), "case={name}");
        assert_eq!(data.as_ref(), *bytes, "case={name}");
    }
}

#[test]
fn registering_bundled_fonts_exposes_the_mono_family() {
    let platform = Arc::new(CosmicTextSystem::new_without_system_fonts(FAMILY));
    let text_system = TextSystem::new(platform);
    register_fonts(&text_system).expect("bundled OpenMono Nerd fonts load");
    let names = text_system.all_font_names();
    assert!(
        names.iter().any(|name| name == FAMILY),
        "families={names:?}"
    );
}

#[test]
fn bundled_fonts_are_open_mono_nerd_with_0_6em_single_cell_advance() -> TestResult {
    for (name, bytes) in BUNDLED_FONTS {
        assert_eq!(&bytes[..4], [0, 1, 0, 0], "case={name} sfnt");
        assert!(contains_utf16be(bytes, FAMILY), "case={name} family");
        let (head, _) = table(bytes, b"head").ok_or("missing head table")?;
        let units_per_em = u32::from(read_u16(bytes, head + 18));
        assert_eq!(units_per_em, 1000, "case={name} units-per-em");
        for ch in ['M', 'i', '→', '\u{E0B0}', '\u{F015}'] {
            let glyph = glyph_for(bytes, ch).ok_or("missing cmap")?;
            assert_ne!(glyph, 0, "case={name} glyph U+{:04X}", u32::from(ch));
            let width = u32::from(advance(bytes, glyph).ok_or("missing hmtx")?);
            assert_eq!(
                width * 10,
                units_per_em * 6,
                "case={name} advance U+{:04X}",
                u32::from(ch)
            );
        }
    }
    Ok(())
}
