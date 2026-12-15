use crate::clients::Client;
use crate::limits::{OUTPUT_ROUNDS, REAP_INTERVAL_MS};
use crate::live::{Live, LiveKey};
use lattice_proc_ipc::{CloseMode, JournalId, Offset};
use lattice_proc_state::ProcCore;
use lattice_proc_sys::{PollFd, PollFlags, StopSignals};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::unix::net::UnixListener;
use std::time::Duration;

/// What one poll slot belongs to.
#[derive(Debug, Clone, Copy)]
enum Source {
    Stop,
    Listener,
    Client(usize),
    Master(LiveKey),
}

/// Single-owner daemon state: listener, stop fd, clients, journals, children,
/// subscriptions, adopted descendants, and pending `Wait` replies.
pub(crate) struct Server {
    pub(crate) core: ProcCore,
    pub(crate) listener: UnixListener,
    pub(crate) stop: StopSignals,
    pub(crate) clients: Vec<Option<Client>>,
    pub(crate) subscriptions: BTreeMap<JournalId, BTreeMap<usize, Offset>>,
    pub(crate) pending_waits: Vec<(usize, JournalId)>,
    pub(crate) children: BTreeMap<LiveKey, Live>,
    pub(crate) sessions: BTreeMap<JournalId, BTreeSet<u32>>,
    pub(crate) descendants: BTreeMap<JournalId, BTreeSet<u32>>,
    pub(crate) closing: BTreeMap<JournalId, CloseMode>,
}

impl Server {
    /// Builds an empty server over a bound listener and stop-signal fd.
    pub(crate) fn new(listener: UnixListener, stop: StopSignals) -> Self {
        Self {
            core: ProcCore::new(),
            listener,
            stop,
            clients: Vec::new(),
            subscriptions: BTreeMap::new(),
            pending_waits: Vec::new(),
            children: BTreeMap::new(),
            sessions: BTreeMap::new(),
            descendants: BTreeMap::new(),
            closing: BTreeMap::new(),
        }
    }

    /// Runs the single-threaded poll loop until a stop signal arrives.
    ///
    /// # Errors
    ///
    /// Fatal `poll`, signal-fd, or `waitpid` failures.
    pub(crate) fn run(&mut self) -> io::Result<()> {
        loop {
            let more = self.service_output();
            let events = self.wait(more.then_some(Duration::ZERO))?;
            if events.is_empty() {
                self.reap_and_maintain()?;
                continue;
            }
            let mut stopped = false;
            for (source, revents) in events {
                match source {
                    Source::Stop => {
                        if self.stop.take_stop()? {
                            stopped = true;
                            break;
                        }
                    }
                    Source::Listener => self.accept_clients(),
                    Source::Client(idx) => self.on_client_event(idx, revents),
                    Source::Master(key) => self.on_master_event(key, revents),
                }
            }
            if stopped {
                return Ok(());
            }
            self.reap_and_maintain()?;
        }
    }

    /// Waits for stop, listener, client, or PTY events; returns ready sources.
    fn wait(&self, forced: Option<Duration>) -> io::Result<Vec<(Source, PollFlags)>> {
        let mut sources = Vec::new();
        let mut fds = Vec::new();
        sources.push(Source::Stop);
        fds.push(PollFd::new(self.stop.fd(), PollFlags::IN));
        sources.push(Source::Listener);
        fds.push(PollFd::new(&self.listener, PollFlags::IN));
        for (idx, client) in self.clients.iter().enumerate() {
            let Some(client) = client else { continue };
            let flags = client_poll_flags(client);
            sources.push(Source::Client(idx));
            fds.push(PollFd::new(&client.sock, flags));
        }
        for (key, live) in &self.children {
            let Some(master) = &live.master else {
                continue;
            };
            let mut flags = PollFlags::IN;
            if live.pending_input.is_some() {
                flags |= PollFlags::OUT;
            }
            sources.push(Source::Master(*key));
            fds.push(PollFd::new(master, flags));
        }
        let timeout = forced.or_else(|| {
            self.needs_tick()
                .then_some(Duration::from_millis(REAP_INTERVAL_MS))
        });
        match lattice_proc_sys::poll(&mut fds, timeout) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(Vec::new()),
            Err(error) => return Err(error),
        }
        let mut ready = Vec::new();
        for (source, fd) in sources.into_iter().zip(fds.iter()) {
            let revents = fd.revents();
            if !revents.is_empty() {
                ready.push((source, revents));
            }
        }
        Ok(ready)
    }

    /// Whether a periodic 50 ms wake is needed to reap children or drain waits.
    fn needs_tick(&self) -> bool {
        !self.children.is_empty()
            || !self.pending_waits.is_empty()
            || self.descendants.values().any(|members| !members.is_empty())
    }

    /// Accepts every pending connection from this uid (LP-11, LP-40).
    fn accept_clients(&mut self) {
        loop {
            match self.listener.accept() {
                Ok((sock, _address)) => {
                    if !lattice_proc_sys::peer_allowed(&sock) {
                        tracing::debug!("refused a client with another uid");
                        continue;
                    }
                    if sock.set_nonblocking(true).is_err() {
                        continue;
                    }
                    let client = Client::new(sock);
                    if let Some(slot) = self.clients.iter_mut().find(|slot| slot.is_none()) {
                        *slot = Some(client);
                    } else {
                        self.clients.push(Some(client));
                    }
                }
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.kind() == io::ErrorKind::Interrupted =>
                {
                    return;
                }
                Err(error) => {
                    tracing::warn!(error = %error, "accept failed");
                    return;
                }
            }
        }
    }

    /// Handles readiness of one client socket.
    fn on_client_event(&mut self, idx: usize, revents: PollFlags) {
        if !matches!(self.clients.get(idx), Some(Some(_))) {
            return;
        }
        if revents.contains(PollFlags::OUT) {
            self.flush_client(idx);
        }
        if !matches!(self.clients.get(idx), Some(Some(_))) {
            return;
        }
        if revents.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            let closing =
                matches!(self.clients.get(idx), Some(Some(client)) if client.close_after_flush);
            if !closing {
                self.read_client(idx);
            }
        }
    }

    /// Alternates fan-out pumping and socket flushing, bounded per wake.
    fn service_output(&mut self) -> bool {
        for _ in 0..OUTPUT_ROUNDS {
            let (emitted, blocked) = self.pump();
            let wrote = self.flush_clients();
            if !emitted && !blocked {
                return false;
            }
            if !wrote {
                return false;
            }
        }
        true
    }
}

/// Poll interest of one client: write queued bytes, read unless closing.
fn client_poll_flags(client: &Client) -> PollFlags {
    if client.close_after_flush {
        PollFlags::OUT
    } else if client.out.is_empty() {
        PollFlags::IN
    } else {
        PollFlags::IN | PollFlags::OUT
    }
}
