//! The single-threaded `poll` loop: listener, clients, PTY masters, child exits.
//!
//! Exits are found by `wait(WNOHANG)` after every wake; while a child lives
//! the loop wakes at least every [`REAP_INTERVAL_MS`]. No signal handler.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use lattice_proc_ipc::{FrameDecoder, JournalId, Offset, Reply, encode_reply};
use lattice_proc_state::{ProcState, Read, Shm};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::fd::OwnedFd;

use crate::fanout::{ClientIdx, Fanout};

/// Poll timeout while a child lives, to reap exits without a SIGCHLD handler.
const REAP_INTERVAL_MS: i64 = 50;
/// Bytes read per `read` from a client or a PTY.
pub(crate) const READ_CHUNK: usize = 64 << 10;
/// Fan-out stops filling a client's output buffer at this size; reads pause too.
pub(crate) const OUT_HIGH: usize = 256 << 10;
/// A client whose output buffer passes this (replies it never reads) is disconnected.
pub(crate) const OUT_MAX: usize = 4 << 20;
/// Pending PTY input per process; excess input is dropped.
pub(crate) const INPUT_MAX: usize = 1 << 20;

/// One connected `latticed`.
#[derive(Debug)]
pub(crate) struct Client {
    pub(crate) sock: UnixStream,
    dec: FrameDecoder,
    pub(crate) out: Vec<u8>,
}

impl Client {
    /// Queues one reply.
    pub(crate) fn send(&mut self, reply: &Reply) {
        encode_reply(reply, &mut self.out);
    }
}

/// A journal and who reads it. The journal and its process table live in the region.
#[derive(Debug)]
pub(crate) struct Slot {
    pub(crate) state: ProcState<Shm>,
    pub(crate) fanout: Fanout,
}

/// The fd table entry of a process not reaped yet. Its record lives in its region.
#[derive(Debug)]
pub(crate) struct Live {
    pub(crate) journal: JournalId,
    pub(crate) pid: u32,
    pub(crate) master: Option<OwnedFd>,
    pub(crate) input: Vec<u8>,
}

impl Live {
    pub(crate) fn new(journal: JournalId, pid: u32, master: Option<OwnedFd>) -> Self {
        let input = Vec::new();
        Self {
            journal,
            pid,
            master,
            input,
        }
    }
}

/// What a poll slot belongs to.
#[derive(Debug, Clone, Copy)]
enum Src {
    Listener,
    Client(ClientIdx),
    Master(u64),
}

/// Daemon state: listening socket, clients, journals, live processes.
#[derive(Debug)]
pub(crate) struct Server {
    pub(crate) listener: UnixListener,
    pub(crate) clients: Vec<Option<Client>>,
    pub(crate) journals: BTreeMap<JournalId, Slot>,
    pub(crate) live: BTreeMap<u64, Live>,
    pub(crate) next_proc: u64,
}

impl Server {
    /// Binds `path`. Creates its directory with mode 0700 and removes a stale socket.
    ///
    /// # Errors
    ///
    /// `AddrInUse` when a daemon already answers on `path`; any bind error.
    pub(crate) fn bind(path: &Path) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        if UnixStream::connect(path).is_ok() {
            return Err(ErrorKind::AddrInUse.into());
        }
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        Self::serve(UnixListener::bind(path)?)
    }

    /// A server with no journal on a bound listener.
    pub(crate) fn serve(listener: UnixListener) -> std::io::Result<Self> {
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            clients: Vec::new(),
            journals: BTreeMap::new(),
            live: BTreeMap::new(),
            next_proc: 1,
        })
    }

    /// Runs forever.
    ///
    /// # Errors
    ///
    /// Only when `poll` itself fails.
    pub(crate) fn run(mut self) -> std::io::Result<()> {
        loop {
            self.pump();
            for (src, ev) in self.wait()? {
                match src {
                    Src::Listener => self.accept(),
                    Src::Client(i) => self.on_client(i, ev),
                    Src::Master(id) => self.on_master(id, ev),
                }
            }
            self.reap();
        }
    }

    /// Polls every fd once; returns the ready ones.
    fn wait(&self) -> std::io::Result<Vec<(Src, PollFlags)>> {
        let mut srcs = vec![Src::Listener];
        let mut fds = vec![PollFd::new(&self.listener, PollFlags::IN)];
        for (i, c) in self.clients.iter().enumerate() {
            let Some(c) = c else { continue };
            let mut ev = PollFlags::empty();
            ev.set(PollFlags::IN, c.out.len() < OUT_HIGH);
            ev.set(PollFlags::OUT, !c.out.is_empty());
            srcs.push(Src::Client(i));
            fds.push(PollFd::new(&c.sock, ev));
        }
        for (id, p) in &self.live {
            let Some(master) = &p.master else { continue };
            let ev = if p.input.is_empty() {
                PollFlags::IN
            } else {
                PollFlags::IN | PollFlags::OUT
            };
            srcs.push(Src::Master(*id));
            fds.push(PollFd::new(master, ev));
        }
        let tick = Timespec {
            tv_sec: 0,
            tv_nsec: REAP_INTERVAL_MS * 1_000_000,
        };
        let live = !self.live.is_empty();
        match rustix::event::poll(&mut fds, live.then_some(&tick)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        }
        let ready = fds.iter().map(PollFd::revents);
        Ok(srcs
            .into_iter()
            .zip(ready)
            .filter(|(_, ev)| !ev.is_empty())
            .collect())
    }

    /// Accepts every pending connection from our own uid.
    fn accept(&mut self) {
        while let Ok((sock, _)) = self.listener.accept() {
            if !admit(&sock) || sock.set_nonblocking(true).is_err() {
                continue;
            }
            let client = Client {
                sock,
                dec: FrameDecoder::new(),
                out: Vec::new(),
            };
            match self.clients.iter().position(Option::is_none) {
                Some(i) => self.clients[i] = Some(client),
                None => self.clients.push(Some(client)),
            }
        }
    }

    fn on_client(&mut self, i: ClientIdx, ev: PollFlags) {
        if ev.contains(PollFlags::OUT) {
            self.flush(i);
        }
        if ev.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            self.read_client(i);
        }
    }

    fn read_client(&mut self, i: ClientIdx) {
        let Some(Some(c)) = self.clients.get_mut(i) else {
            return;
        };
        let mut buf = vec![0; READ_CHUNK];
        match c.sock.read(&mut buf) {
            Ok(0) => return self.disconnect(i),
            Ok(n) => c.dec.push(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted => {
                return;
            }
            Err(_) => return self.disconnect(i),
        }
        loop {
            let Some(Some(c)) = self.clients.get_mut(i) else {
                return;
            };
            match c.dec.next_frame() {
                Ok(None) => break,
                Ok(Some(frame)) => {
                    if !self.handle(i, &frame) {
                        return self.disconnect(i);
                    }
                }
                Err(_) => return self.disconnect(i),
            }
        }
        self.flush(i);
    }

    /// Writes as much queued output as the socket takes, without blocking.
    pub(crate) fn flush(&mut self, i: ClientIdx) {
        let Some(Some(c)) = self.clients.get_mut(i) else {
            return;
        };
        while !c.out.is_empty() {
            match send(&c.sock, &c.out) {
                Ok(0) => return self.disconnect(i),
                Ok(n) => drop(c.out.drain(..n)),
                Err(e)
                    if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted =>
                {
                    break;
                }
                Err(_) => return self.disconnect(i),
            }
        }
        if c.out.len() > OUT_MAX {
            self.disconnect(i);
        }
    }

    pub(crate) fn disconnect(&mut self, i: ClientIdx) {
        if let Some(slot) = self.clients.get_mut(i) {
            *slot = None;
        }
        for s in self.journals.values_mut() {
            s.fanout.unsubscribe(i);
        }
    }

    /// Moves journal entries into subscriber buffers, up to [`OUT_HIGH`] each.
    fn pump(&mut self) {
        let clients = &mut self.clients;
        for (id, slot) in &mut self.journals {
            slot.fanout.pump(&slot.state, |ci, read| {
                let Some(Some(c)) = clients.get_mut(ci) else {
                    return false;
                };
                if c.out.len() >= OUT_HIGH {
                    return false;
                }
                let journal = id.clone();
                match read {
                    Read::Entry { off, entry, .. } => c.send(&Reply::Entry {
                        journal,
                        off: Offset::from_raw(*off),
                        entry: crate::procs::to_wire(entry),
                    }),
                    Read::Gap { new_start } => c.send(&Reply::Gap {
                        journal,
                        new_start: Offset::from_raw(*new_start),
                    }),
                    Read::Empty => return false,
                }
                true
            });
        }
        for i in 0..self.clients.len() {
            self.flush(i);
        }
    }
}

/// A write to a client that never raises `SIGPIPE`: a failed `execve` resets it to its
/// default, and a hung-up client must never kill the daemon (14-proc-state.md, rule 15).
pub(crate) fn send(sock: &UnixStream, buf: &[u8]) -> std::io::Result<usize> {
    #[cfg(target_os = "linux")]
    let flags = rustix::net::SendFlags::NOSIGNAL;
    #[cfg(not(target_os = "linux"))]
    let flags = rustix::net::SendFlags::empty();
    Ok(rustix::net::send(sock, buf, flags)?)
}

/// Peer uid check. Linux: `SO_PEERCRED`. macOS: rustix has no `getpeereid`; the 0700 dir
/// guards. macOS has no `MSG_NOSIGNAL` either (see [`send`]): the socket suppresses `SIGPIPE`.
fn admit(sock: &UnixStream) -> bool {
    #[cfg(target_os = "linux")]
    return rustix::net::sockopt::socket_peercred(sock)
        .is_ok_and(|c| c.uid == rustix::process::getuid());
    #[cfg(not(target_os = "linux"))]
    return rustix::net::sockopt::set_socket_nosigpipe(sock, true).is_ok();
}
