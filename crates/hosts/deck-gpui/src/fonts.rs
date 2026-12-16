//! Bundled deck monospace font: OpenMono Nerd (SIL OFL 1.1).
//!
//! The TTF files are embedded in the crate and registered with the GPUI text
//! system before a window opens, so the `mono` token family resolves without a
//! system font install.

use std::borrow::Cow;

use gpui::{Result, TextSystem};

/// Family name of the bundled monospace font.
pub const FAMILY: &str = "OpenMono Nerd";

/// Bundled OpenMono Nerd TTF files: file name and bytes.
pub const BUNDLED_FONTS: [(&str, &[u8]); 6] = [
    (
        "OpenMonoNerd-Regular.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-Regular.ttf"),
    ),
    (
        "OpenMonoNerd-Italic.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-Italic.ttf"),
    ),
    (
        "OpenMonoNerd-Medium.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-Medium.ttf"),
    ),
    (
        "OpenMonoNerd-SemiBold.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-SemiBold.ttf"),
    ),
    (
        "OpenMonoNerd-Bold.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-Bold.ttf"),
    ),
    (
        "OpenMonoNerd-BoldItalic.ttf",
        include_bytes!("../assets/fonts/openmono-nerd/ttf/OpenMonoNerd-BoldItalic.ttf"),
    ),
];

/// Returns the bundled font bytes for `TextSystem::add_fonts`.
pub fn font_data() -> Vec<Cow<'static, [u8]>> {
    BUNDLED_FONTS
        .iter()
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect()
}

/// Registers the bundled OpenMono Nerd fonts with a GPUI text system.
///
/// # Errors
///
/// The platform text system rejected the bundled font data.
pub fn register_fonts(text_system: &TextSystem) -> Result<()> {
    text_system.add_fonts(font_data())
}
