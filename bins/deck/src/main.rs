#![doc = include_str!("../README.md")]

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use nsh_platform_macos::{AppOptions, AppSource, Root, run_app};

    /// Desktop canvas size (artboard "Desktop / Web — Advanced workspace").
    const DESKTOP: (i32, i32) = (1440, 900);
    /// Mobile canvas size (artboards "Mobile — …").
    const MOBILE: (i32, i32) = (390, 844);

    logs();
    // One deck per data dir (specs/core/00-system-model.md, rule 2).
    // TBD: focus the first instance (specs/core/00-system-model.md, Open questions)?
    // `main` owns the lock: the dir stays held until the process ends.
    let _deck_lock = match lattice_deck::hold_deck_dir(None) {
        Ok(lock) => lock,
        Err(code) => {
            let why = match code {
                "deck.already_running" => "another deck holds this data dir",
                _ => "the deck data dir is missing or unusable",
            };
            eprintln!("{code}: {why}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let mobile = std::env::var("LATTICE_DECK_LAYOUT").is_ok_and(|v| v == "mobile");
    let options = AppOptions {
        title: "Lattice".to_owned(),
        app_id: "dev.lattice.deck".to_owned(),
        size: if mobile { MOBILE } else { DESKTOP },
        keep_size: true,
        ..AppOptions::default()
    };
    run_app(
        AppSource::Rust(Root::of::<lattice_deck::DeckApp>()),
        options,
    )
}

/// Logs to stderr, filtered by `RUST_LOG` as in `latticed`; `warn` when it is unset.
#[cfg(target_os = "macos")]
fn logs() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::filter::LevelFilter;

    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::WARN.into())
        .from_env_lossy();
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

/// Only macOS has a window backend wired in this demo.
#[cfg(not(target_os = "macos"))]
fn main() {}
