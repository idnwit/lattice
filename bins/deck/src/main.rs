#![doc = include_str!("../README.md")]

#[cfg(test)]
mod demo_worker;
mod error;
#[cfg(test)]
mod fixtures;
mod host;
mod io;
mod link;
mod logging;
mod startup;
#[cfg(test)]
mod tests;
mod uplink;

use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{TryRecvError, sync_channel};

use clap::Parser;
use error::DeckError;
use gpui::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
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
    /// Initially active pinned worker peer id; every pinned worker is bound
    /// regardless, and the first pinned worker is active by default.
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
        Err(error) => write_failure(&error),
    }
}

/// Writes `<code>: <message>` and LF to stderr and exits nonzero.
fn write_failure(error: &DeckError) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    // Err: stderr is gone; the nonzero exit status still reports the failure.
    let _ignored = writeln!(stderr, "{}: {}", error.code(), error.message());
    ExitCode::FAILURE
}

/// Resolves the data dir, opens the log, starts the node, binds every pinned
/// worker, and runs the deck window until the app quits. The guard flushes
/// accepted log lines when the app exits.
fn run(mut args: Args) -> Result<(), DeckError> {
    let data_dir = startup::data_dir(args.data_dir.take())?;
    let guard = logging::init(&data_dir)?;
    tracing::info!(data_dir = %data_dir.display(), "deck log started");
    let result = start_deck(args, data_dir);
    match &result {
        Ok(()) => tracing::info!("deck stopped"),
        Err(error) => tracing::error!(code = error.code(), detail = error.message(), "deck failed"),
    }
    drop(guard);
    result
}

fn start_deck(args: Args, data_dir: PathBuf) -> Result<(), DeckError> {
    let started = startup::start(data_dir, args.bind, args.relay, args.worker)?;
    // Without a relay no path is relayed, so the host name is never shown.
    let relay_host = started
        .relay
        .map(|relay| relay.ip().to_string())
        .unwrap_or_default();
    let deck = host::DeckHost::new(
        Box::new(started.io),
        started.workers,
        started.selected,
        relay_host,
    )
    .map_err(|error| DeckError::io(format!("deck host: {error}")))?;
    let window_size = size(px(args.width), px(args.height));
    tracing::info!(
        bind = %args.bind,
        width = args.width,
        height = args.height,
        "deck started"
    );
    let (window_failure, failed_window) = sync_channel::<String>(1);
    gpui_platform::application().run(move |cx| {
        let host = host::start(deck, cx);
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
                if window_failure.try_send(error.to_string()).is_err() {
                    // The app already quit; no caller is left for the diagnostic.
                }
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        // One window: closing it ends the deck.
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
    match failed_window.try_recv() {
        Ok(detail) => Err(DeckError::window(format!(
            "cannot open the deck window: {detail}"
        ))),
        Err(TryRecvError::Empty | TryRecvError::Disconnected) => Ok(()),
    }
}
