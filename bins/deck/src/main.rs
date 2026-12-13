#![doc = include_str!("../README.md")]

mod demo_worker;
mod fixtures;
mod host;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::process::ExitCode;

use clap::Parser;
use gpui::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use lattice_rpc::RpcConn;

/// GPUI deck arguments.
#[derive(Debug, Parser)]
#[command(
    name = "lattice-deck",
    about = "Run the Lattice deck with the in-process demo worker"
)]
struct Args {
    /// Initial window width in points.
    #[arg(long, default_value_t = 1280.0)]
    width: f32,
    /// Initial window height in points.
    #[arg(long, default_value_t = 800.0)]
    height: f32,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lattice-deck: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Connects to the demo worker and runs the deck window until the app quits.
fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    let rpc = demo_worker::connect()?;
    let watch = RpcConn::new(rpc.conn().clone());
    let deck = host::DeckHost::new(rpc)?;
    let window_size = size(px(args.width), px(args.height));
    gpui_platform::application().run(move |cx| {
        let host = host::start(deck, watch, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                window_size,
                cx,
            ))),
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, move |_, cx| {
            cx.new(|cx| host::deck_view(&host, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("lattice-deck: cannot open the deck window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        // One window: closing it ends the deck.
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
    Ok(())
}
