#![doc = include_str!("../README.md")]

mod args;
#[cfg(test)]
mod demo_worker;
mod error;
#[cfg(test)]
mod fixtures;
mod host;
mod io;
mod link;
mod logging;
mod shortcuts_file;
mod startup;
#[cfg(test)]
mod tests;
mod uplink;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use args::{Args, Invocation};
use error::DeckError;
use gpui::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

fn main() -> ExitCode {
    match args::parse(std::env::args_os()) {
        Ok(Invocation::Display(text)) => write_stdout(&text),
        Ok(Invocation::Run(args)) => match run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => write_failure(&error),
        },
        Err(error) => write_failure(&error),
    }
}

/// Writes help or version text to stdout and flushes it (DK-21).
fn write_stdout(text: &str) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    if stdout.write_all(text.as_bytes()).is_err() || stdout.flush().is_err() {
        return write_failure(&DeckError::io("writing stdout failed"));
    }
    ExitCode::SUCCESS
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
    let (shortcuts, store) = shortcuts_file::open(&data_dir);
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
        if let Err(error) = lattice_deck_gpui::fonts::register_fonts(cx.text_system()) {
            tracing::error!(error = %error, "bundled OpenMono Nerd fonts failed to load");
        }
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
            cx.new(|cx| host::deck_view(&host, cx).with_shortcuts(shortcuts, store))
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
    window_result(&failed_window)
}

/// Maps the window-open status channel to the process result: a sent detail is
/// a `deck.window` failure; an empty or disconnected channel is a clean exit.
fn window_result(failed_window: &Receiver<String>) -> Result<(), DeckError> {
    match failed_window.try_recv() {
        Ok(detail) => Err(DeckError::window(format!(
            "cannot open the deck window: {detail}"
        ))),
        Err(TryRecvError::Empty | TryRecvError::Disconnected) => Ok(()),
    }
}
