//! The generated token module matches `docs/design-system/tokens.json`, read
//! independently at test time.

use std::error::Error;

use lattice_deck_gpui::tokens::{
    TypeStyle, color, focus, font, layout, opacity, row, shadow, typo,
};
use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

fn tokens() -> Result<Value, Box<dyn Error>> {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/design-system/tokens.json"
    ))?;
    Ok(serde_json::from_str(&raw)?)
}

fn hex(value: &str) -> Result<[f32; 3], Box<dyn Error>> {
    let digits = value.trim_start_matches('#');
    let channel = |at: usize| -> Result<f32, Box<dyn Error>> {
        let pair = digits.get(at..at + 2).ok_or("short hex color")?;
        Ok(f32::from(u8::from_str_radix(pair, 16)?) / 255.0)
    };
    Ok([channel(0)?, channel(2)?, channel(4)?])
}

fn number(json: &Value, path: &[&str]) -> Result<f32, Box<dyn Error>> {
    let value = path.iter().fold(json, |node, key| &node[*key]);
    Ok(value.as_f64().ok_or("not a number")? as f32)
}

#[test]
fn colors_match_their_json_values() -> TestResult {
    let json = tokens()?;
    let cases = [
        ("bg/0", color::BG_0),
        ("accent", color::ACCENT),
        ("status/wait", color::STATUS_WAIT),
        ("line/subtle", color::LINE_SUBTLE),
    ];
    for (key, got) in cases {
        let want = hex(json["color"][key]["value"].as_str().ok_or("color value")?)?;
        assert_eq!([got.r, got.g, got.b], want, "case={key}");
        assert_eq!(got.a, 1.0, "case={key}");
    }
    Ok(())
}

#[test]
fn type_styles_use_the_first_family_of_their_stack() -> TestResult {
    let json = tokens()?;
    let body: TypeStyle = typo::BODY;
    assert_eq!(body.family, font::SANS);
    assert_eq!(body.size, number(&json, &["type", "body", "size"])?);
    let stack = json["font"]["sans"].as_str().ok_or("font stack")?;
    assert!(stack.starts_with(font::SANS));
    let upper = json["type"]["label"]["case"].as_str() == Some("upper");
    assert_eq!(typo::LABEL.upper, upper);
    Ok(())
}

#[test]
fn numbers_match_their_json_values() -> TestResult {
    let json = tokens()?;
    assert_eq!(row::ROW_SM, number(&json, &["row", "row/sm"])?);
    assert_eq!(
        opacity::DISABLED_OPACITY,
        number(&json, &["opacity", "DISABLED_OPACITY", "value"])?
    );
    let pane = json["focus"]["pane"].as_str().ok_or("focus.pane")?;
    assert!(
        pane.contains(&format!(" {}px", focus::PANE_WIDTH)),
        "pane={pane}"
    );
    assert_eq!(layout::HAIRLINE, number(&json, &["layout", "hairline"])?);
    assert_eq!(
        layout::DIALOG_WIDTH,
        number(&json, &["layout", "dialog/width"])?
    );
    assert_eq!(
        layout::PANEL_WORKER,
        number(&json, &["layout", "panel/worker"])?
    );
    assert_eq!(
        layout::PANEL_TOOLS,
        number(&json, &["layout", "panel/tools"])?
    );
    assert_eq!(
        layout::SETTINGS_CONTROL,
        number(&json, &["layout", "settings/control"])?
    );
    assert_eq!(color::SCRIM.r, 0.0);
    assert_eq!(color::SCRIM.g, 0.0);
    assert_eq!(color::SCRIM.b, 0.0);
    assert!((color::SCRIM.a - (0x88 as f32 / 255.0)).abs() < 1e-5);
    Ok(())
}

#[test]
fn ansi_palette_matches_json_values() -> TestResult {
    let json = tokens()?;
    let list = json["ansi"].as_array().ok_or("ansi array")?;
    assert_eq!(lattice_deck_gpui::tokens::ANSI.len(), list.len());
    for (index, entry) in list.iter().enumerate() {
        let raw = entry.as_str().ok_or("ansi value")?;
        let want = hex(raw)?;
        let got = lattice_deck_gpui::tokens::ANSI[index];
        assert_eq!([got.r, got.g, got.b], want, "case=ansi[{index}]");
        assert_eq!(got.a, 1.0, "case=ansi[{index}]");
    }
    Ok(())
}

#[test]
fn terminal_font_and_type_match_json_values() -> TestResult {
    let json = tokens()?;
    let mono = json["font"]["mono"].as_str().ok_or("font/mono")?;
    assert!(mono.contains(lattice_deck_gpui::tokens::font::MONO));
    let term = json["type"]["mono/term"].as_object().ok_or("mono/term")?;
    let style = lattice_deck_gpui::tokens::typo::MONO_TERM;
    assert_eq!(style.family, lattice_deck_gpui::tokens::font::MONO);
    assert_eq!(style.size, term["size"].as_f64().ok_or("size")? as f32);
    assert_eq!(style.line, term["line"].as_f64().ok_or("line")? as f32);
    assert_eq!(
        style.weight,
        term["weight"].as_u64().ok_or("weight")? as u16
    );
    Ok(())
}

#[test]
fn shadow_overlay_matches_json_values() -> TestResult {
    let json = tokens()?;
    let overlay = json["shadow"]["overlay"].as_str().ok_or("shadow.overlay")?;
    assert!(overlay.contains("8px"));
    assert!(overlay.contains("24px"));
    assert_eq!(shadow::OVERLAY.offset_x, 0.0);
    assert_eq!(shadow::OVERLAY.offset_y, 8.0);
    assert_eq!(shadow::OVERLAY.blur_radius, 24.0);
    assert_eq!(shadow::OVERLAY.color.r, 0.0);
    assert_eq!(shadow::OVERLAY.color.g, 0.0);
    assert_eq!(shadow::OVERLAY.color.b, 0.0);
    assert!((shadow::OVERLAY.color.a - (170.0 / 255.0)).abs() < 1e-5);
    Ok(())
}
