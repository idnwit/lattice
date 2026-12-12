#![doc = include_str!("../README.md")]

#[cfg(target_os = "linux")]
mod fixtures;
#[cfg(target_os = "linux")]
mod mock;

/// The GTK 4 harness body; compiled only where NSH platform validation exists.
#[cfg(target_os = "linux")]
mod harness {
    use std::rc::Rc;

    use crate::mock::{DemoViewer, MockHost};
    use clap::Parser;
    use lattice_deck_model::ShellInput;
    use lattice_deck_ui::{Delivery, InputSink, deck_shell};
    use nsh_core::prelude::*;

    /// Temporary Linux deck harness arguments.
    #[derive(Debug, Parser)]
    #[command(
        name = "lattice-deck",
        about = "Run the temporary Lattice deck harness"
    )]
    struct Args {
        /// Initial window width in points.
        #[arg(long, default_value_t = 1280)]
        width: i32,
        /// Initial window height in points.
        #[arg(long, default_value_t = 800)]
        height: i32,
    }

    #[component]
    fn HarnessApp() -> impl IntoElement {
        let initial_host = MockHost::new(DemoViewer::new());
        let initial_frame = initial_host.frame();
        let host = stored(initial_host);
        let frame = signal(initial_frame);
        let on_input: InputSink = Rc::new(move |input: ShellInput| {
            host.with(|host| {
                let routed = host.input(input);
                // The refusal notice lives in the frame, so it is republished
                // on refusal too.
                frame.set(host.frame());
                match routed {
                    Ok(()) => Delivery::Accepted,
                    Err(_refusal) => Delivery::Refused,
                }
            })
        });
        nsh_core::element::desktop::window()
            .id("main")
            .title("Lattice")
            .content(move || deck_shell(frame, on_input.clone()))
    }

    /// Runs the harness window until it closes.
    pub(super) fn run() -> impl std::process::Termination {
        let args = Args::parse();
        nsh_platform_linux::run_app(
            nsh_platform_linux::AppSource::Rust(nsh_platform_linux::Root::of::<HarnessApp>()),
            nsh_platform_linux::AppOptions {
                title: "Lattice".to_owned(),
                app_id: "dev.lattice.DeckHarness".to_owned(),
                size: (args.width, args.height),
                ..Default::default()
            },
        )
    }
}

#[cfg(target_os = "linux")]
fn main() -> impl std::process::Termination {
    harness::run()
}

/// The harness has no renderer outside Linux; fail loudly instead of breaking
/// workspace builds on other platforms.
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!(
        "lattice-deck: the deck harness runs on Linux only (GTK 4 / NSH platform validation)"
    );
    std::process::ExitCode::FAILURE
}
