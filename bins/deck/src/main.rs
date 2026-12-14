#![doc = include_str!("../README.md")]

#[cfg(test)]
mod demo_worker;
mod fixtures;
mod host;
mod link;
mod startup;
#[cfg(test)]
mod tests;
mod uplink;

use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use gpui::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use lattice_deck_model::WorkerId;
use lattice_link_contract::NodeId;

/// Wildcard IPv4 bind with an ephemeral port: the deck only dials.
const ANY_BIND: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

/// GPUI deck arguments.
#[derive(Debug, Parser)]
#[command(
    name = "lattice-deck",
    about = "Run the Lattice deck against its paired worker"
)]
struct Args {
    /// Exact data directory holding `config.toml` and the identity key
    /// (PAIR-15); defaults to `$LATTICE_DATA_DIR`, then the platform path.
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// UDP endpoint the deck node binds.
    #[arg(long, default_value_t = ANY_BIND)]
    bind: SocketAddr,
    /// Relay endpoint overriding `[relay] addr` of `config.toml` (PAIR-36);
    /// with neither, the node reaches the worker over direct chains only.
    #[arg(long)]
    relay: Option<SocketAddr>,
    /// Pinned worker peer id; needed only when several workers are pinned.
    #[arg(long)]
    worker: Option<NodeId>,
    /// Initial window width in points.
    #[arg(long, default_value_t = 1280.0)]
    width: f32,
    /// Initial window height in points.
    #[arg(long, default_value_t = 800.0)]
    height: f32,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lattice-deck: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Starts the node, dials the pinned worker, and runs the deck window until
/// the app quits.
fn run(args: Args) -> Result<(), Box<dyn Error>> {
    let data_dir = startup::data_dir(args.data_dir)?;
    let (node, worker, relay) = startup::start(data_dir, args.bind, args.relay, args.worker)?;
    let id = WorkerId::new(&worker.peer.to_hex()).ok_or("peer id fits a worker id")?;
    // Without a relay no path is relayed, so the host name is never shown.
    let relay_host = relay
        .map(|relay| relay.ip().to_string())
        .unwrap_or_default();
    let deck = host::DeckHost::new(id, worker.title, relay_host)?;
    let uplink = startup::uplink(&node, worker.peer);
    let window_size = size(px(args.width), px(args.height));
    gpui_platform::application().run(move |cx| {
        startup::shut_down_on_quit(node, cx);
        let host = host::start(deck, uplink, cx);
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
