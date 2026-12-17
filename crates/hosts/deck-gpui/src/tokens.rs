//! Design tokens, generated at build time from
//! `docs/design-system/tokens.json` (the only source). Never hard-code a
//! value that lives here.

/// A type style: family, size, line height, weight, tracking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeStyle {
    /// Font family: the first family of the token stack.
    pub family: &'static str,
    /// Font size, points.
    pub size: f32,
    /// Line height, points.
    pub line: f32,
    /// Font weight (100–900).
    pub weight: u16,
    /// Letter spacing, in ems.
    pub tracking_em: f32,
    /// Uppercase transform.
    pub upper: bool,
}

/// A drop-shadow token: offsets, blur radius, and color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowToken {
    /// Horizontal offset, points.
    pub offset_x: f32,
    /// Vertical offset, points.
    pub offset_y: f32,
    /// Blur radius, points.
    pub blur_radius: f32,
    /// Shadow color.
    pub color: gpui::Rgba,
}

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));
