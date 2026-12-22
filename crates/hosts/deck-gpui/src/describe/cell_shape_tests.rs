use super::*;

fn chars(range: std::ops::RangeInclusive<u32>) -> impl Iterator<Item = char> {
    range.filter_map(char::from_u32)
}

#[test]
fn vt62_every_box_and_block_code_point_has_a_shape() {
    for ch in chars(0x2500..=0x259F) {
        assert!(cell_shape(&ch.to_string()).is_some(), "case={ch}");
    }
}

#[test]
fn vt62_other_text_stays_with_the_font() {
    for text in ["", " ", "a", "界", "\u{24FF}", "\u{25A0}", "──", "─\u{301}"] {
        assert_eq!(cell_shape(text), None, "case={text:?}");
    }
}

#[test]
fn vt63_shades_are_quarter_half_and_three_quarter_tone() {
    for (ch, opacity) in [("░", 0.25), ("▒", 0.5), ("▓", 0.75)] {
        let shape = cell_shape(ch).expect("shade has a shape");
        assert_eq!(shape, Shape::Shade(opacity), "case={ch}");
        assert_eq!(shape.opacity(), opacity, "case={ch}");
    }
    let full = cell_shape("█").expect("full block has a shape");
    assert_eq!(full.opacity(), 1.0);
}
