//! The node side of the control socket: a bounded number of clients, a bounded
//! request, and no wait on a silent one.

use super::ControlError;
use super::request;
use super::socket::SocketDir;
use crate::pairing::PairingHandle;
use crate::pin_book::InviteOutcome;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Clients served at once.
const MAX_CLIENTS: usize = 8;

/// The whole request arrives within this, or the client is dropped.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How often a waiting invite looks for its client and its end.
const INVITE_POLL: Duration = Duration::from_millis(100);

/// Pause after a failed accept, so a lack of descriptors cannot spin.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// The accept thread of one node's control socket.
pub(crate) struct ControlServer {
    dir: SocketDir,
    stop: SyncSender<()>,
    accept: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub(crate) fn start(data_dir: &Path, pairing: PairingHandle) -> Result<Self, ControlError> {
        let dir = SocketDir::new(data_dir)?;
        let listener = dir.bind()?;
        let (stop, stopped) = sync_channel(1);
        let accept = thread::Builder::new()
            .name("lattice-control".to_owned())
            .spawn(move || accept_loop(&listener, &pairing, &stopped))?;
        Ok(Self {
            dir,
            stop,
            accept: Some(accept),
        })
    }

    /// Ends the accept thread and its clients and removes the socket file.
    pub(crate) fn stop(&mut self) -> bool {
        let Some(accept) = self.accept.take() else {
            return true;
        };
        // `Full` cannot happen: this is the only send.
        let signalled = self.stop.try_send(()).is_ok();
        // Wakes the blocking accept. A removed socket file leaves the thread
        // parked, so it is not joined then.
        let woken = UnixStream::connect(self.dir.socket()).is_ok();
        let joined = woken && accept.join().is_ok();
        let removed = std::fs::remove_file(self.dir.socket()).is_ok();
        signalled && joined && removed
    }
}

fn accept_loop(listener: &UnixListener, pairing: &PairingHandle, stopped: &Receiver<()>) {
    let mut clients: Vec<JoinHandle<()>> = Vec::new();
    for stream in listener.incoming() {
        if stopped.try_recv().is_ok() {
            break;
        }
        let Ok(stream) = stream else {
            thread::sleep(ACCEPT_BACKOFF);
            continue;
        };
        clients.retain(|client| !client.is_finished());
        if clients.len() >= MAX_CLIENTS {
            answer(&stream, "error node.live_pin_queue_full");
            continue;
        }
        let pairing = pairing.clone();
        match thread::Builder::new()
            .name("lattice-control-client".to_owned())
            .spawn(move || serve(&stream, &pairing))
        {
            Ok(client) => clients.push(client),
            Err(error) => tracing::warn!(%error, "control client not served"),
        }
    }
    for client in clients {
        if client.join().is_err() {
            tracing::warn!("control client thread failed");
        }
    }
}

/// Returns whether the client still reads.
fn answer(mut stream: &UnixStream, line: &str) -> bool {
    stream.set_write_timeout(Some(REQUEST_TIMEOUT)).is_ok()
        && stream.write_all(format!("{line}\n").as_bytes()).is_ok()
}

fn serve(stream: &UnixStream, pairing: &PairingHandle) {
    let Some(request) = request::read(stream, REQUEST_TIMEOUT) else {
        answer(stream, "error pair.json");
        return;
    };
    match request.verb.as_str() {
        "invite" => serve_invite(stream, pairing),
        _ => {
            tracing::debug!(
                verb = request.verb,
                bytes = request.payload.len(),
                "control request refused"
            );
            answer(stream, "error node.unsupported");
        }
    }
}

/// `ok <payload>`, then one line for how the invite ended. The invite ends
/// with the client (PAIR-63).
fn serve_invite(stream: &UnixStream, pairing: &PairingHandle) {
    let invite = match pairing.open_invite() {
        Ok(invite) => invite,
        Err(error) => {
            answer(stream, &format!("error {}", error.code()));
            return;
        }
    };
    if !answer(stream, &format!("ok {}", invite.payload().trim_end())) {
        return;
    }
    if stream.set_read_timeout(Some(INVITE_POLL)).is_err() {
        return;
    }
    loop {
        let line = match invite.try_outcome() {
            Ok(None) if client_waits(stream) => continue,
            Ok(None) => return,
            Ok(Some(InviteOutcome::Paired { peer, name })) => format!("paired {peer} {name}"),
            Ok(Some(InviteOutcome::Timeout)) => "error pair.timeout".to_owned(),
            Ok(Some(InviteOutcome::Replaced)) => "replaced".to_owned(),
            Ok(Some(InviteOutcome::Failed { code })) => format!("error {code}"),
            Err(error) => format!("error {}", error.code()),
        };
        answer(stream, &line);
        return;
    }
}

/// Waits [`INVITE_POLL`] for the client to go away. A client that sends more
/// after its request is dropped too.
fn client_waits(mut stream: &UnixStream) -> bool {
    matches!(
        stream.read(&mut [0]),
        Err(error) if matches!(
            error.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
        )
    )
}
