/// Byte-identical `lattice:app@1.0.0` WIT snapshot of WA-1.
///
/// The text is stored in `wit/app.wit` so both Rust and non-Rust tooling can
/// consume exactly the same bytes.
pub const APP_WIT_V1: &str = include_str!("../wit/app.wit");

/// The additive `lattice:app@1.1.0` WIT snapshot of WA-18 through WA-20.
///
/// It lives in `wit/1.1.0/app.wit`; the directory loader for the 1.0.0
/// snapshot ignores other version subdirectories.
pub const APP_WIT_V1_1: &str = include_str!("../wit/1.1.0/app.wit");

/// Alias of [`APP_WIT_V1_1`] named by its exact version.
pub const APP_WIT_1_1_0: &str = APP_WIT_V1_1;

/// The additive `lattice:app@1.2.0` runner `fs-host` WIT snapshot.
pub const APP_WIT_V1_2: &str = include_str!("../wit/1.2.0/app.wit");

/// Alias of [`APP_WIT_V1_2`] named by its exact version.
pub const APP_WIT_1_2_0: &str = APP_WIT_V1_2;

/// The additive `lattice:app@1.3.0` async runner capability WIT snapshot.
pub const APP_WIT_V1_3: &str = include_str!("../wit/1.3.0/app.wit");

/// Alias of [`APP_WIT_V1_3`] named by its exact version.
pub const APP_WIT_1_3_0: &str = APP_WIT_V1_3;

/// The additive `lattice:app@1.4.0` async timer capability and `tick` export
/// WIT snapshot (WA-47 through WA-56).
pub const APP_WIT_V1_4: &str = include_str!("../wit/1.4.0/app.wit");

/// Alias of [`APP_WIT_V1_4`] named by its exact version.
pub const APP_WIT_1_4_0: &str = APP_WIT_V1_4;
