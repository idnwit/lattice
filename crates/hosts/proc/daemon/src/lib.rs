#![doc = include_str!("../README.md")]

mod clients;
mod descendants;
mod dispatch;
mod error;
mod fanout;
mod input;
mod limits;
mod live;
mod server;

use std::os::unix::net::{UnixListener, UnixStream};

use lattice_proc_sys::StopSignals;

use crate::server::Server;

/// Runs the process daemon on `listener` until `stop` becomes readable.
///
/// # Errors
///
/// A fatal `poll`, signal-descriptor, or `waitpid` failure.
pub fn run_server(listener: UnixListener, stop: StopSignals) -> std::io::Result<()> {
    let mut server = Server::new(listener, stop);
    server.run()
}

/// Creates a stop descriptor pair for in-process servers: pass the first
/// value to [`run_server`] and write to the returned stream to stop it.
///
/// # Errors
///
/// The socket pair cannot be created.
pub fn stop_channel() -> std::io::Result<(StopSignals, UnixStream)> {
    let (reader, writer) = UnixStream::pair()?;
    Ok((StopSignals::from_fd(reader.into()), writer))
}
