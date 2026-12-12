//! Generated token catalog smoke tests.

use lattice_deck_ui::tokens::{SPACE_SCALE, TypeStyle, focus, font, typo};

#[test]
fn generated_type_styles_are_token_values() {
    assert_eq!(
        typo::BODY,
        TypeStyle {
            family: font::SANS,
            size: 13.0,
            line: 18.0,
            weight: 400,
            tracking_em: 0.0,
            upper: false,
        }
    );
    assert!(SPACE_SCALE.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn focus_widths_are_parsed_from_the_shadow_tokens() {
    assert_eq!(focus::ROW_WIDTH, 2.0);
    assert_eq!(focus::PANE_WIDTH, 1.0);
}
