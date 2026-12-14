//! `DatagramIo` over one UDP socket, plus the owner's readiness wait.

use crate::wake::UdpWake;
use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use mio::{Events, Interest, Poll, Token};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Most datagrams one owner turn receives before `try_recv` reports none, so
/// a flood never starves commands, timers, or a stop signal (LD-25). 64
/// matches the relay loop: a turn stays short while amortizing the wait.
pub const MAX_DATAGRAMS_PER_TURN: usize = 64;

/// Consecutive receive errors after which the backlog is dropped and the
/// owner waits for fresh readiness, so a broken socket never spins it.
/// Fewer errors keep reading: datagrams queued behind one failed read are
/// not stranded by edge-triggered readiness.
pub(crate) const MAX_RECV_ERROR_STREAK: u32 = 3;

/// Largest UDP payload, so no datagram is ever cut.
const RECV_BUFFER_BYTES: usize = 65_535;
/// Readiness events one wait collects: the socket and the wake.
const EVENT_CAPACITY: usize = 4;
const SOCKET: Token = Token(0);
const WAKE: Token = Token(1);

/// Nonblocking UDP implementation of raw datagram I/O.
///
/// The single owner drives it in turns: [`Self::wait`] blocks until the
/// socket has input, a blocked send can resume, a [`UdpWake`] rings, or the
/// timeout ends; then `try_recv` hands out at most
/// [`MAX_DATAGRAMS_PER_TURN`] datagrams before the next wait.
#[derive(Debug)]
pub struct UdpIo {
    socket: mio::net::UdpSocket,
    local: SocketAddr,
    poll: Poll,
    events: Events,
    waker: Arc<mio::Waker>,
    /// Datagrams `try_recv` may still hand out this turn.
    budget: usize,
    /// The socket may hold unread datagrams, so the next wait must not block.
    backlog: bool,
    /// Write readiness is registered because a send would have blocked.
    want_write: bool,
    /// Consecutive failed reads, reset by any datagram or `WouldBlock`.
    recv_errors: u32,
}

impl UdpIo {
    /// Binds a nonblocking UDP socket and its readiness poller.
    pub fn bind(addr: SocketAddr) -> Result<Self, LinkIoError> {
        let std = std::net::UdpSocket::bind(addr).map_err(io_error)?;
        std.set_nonblocking(true).map_err(io_error)?;
        let local = std.local_addr().map_err(io_error)?;
        let mut socket = mio::net::UdpSocket::from_std(std);
        let poll = Poll::new().map_err(io_error)?;
        poll.registry()
            .register(&mut socket, SOCKET, Interest::READABLE)
            .map_err(io_error)?;
        let waker = Arc::new(mio::Waker::new(poll.registry(), WAKE).map_err(io_error)?);
        Ok(Self {
            socket,
            local,
            poll,
            events: Events::with_capacity(EVENT_CAPACITY),
            waker,
            budget: MAX_DATAGRAMS_PER_TURN,
            // Drain once before the first block, whatever arrived before it.
            backlog: true,
            want_write: false,
            recv_errors: 0,
        })
    }

    /// A cross-thread handle that ends this socket's [`Self::wait`].
    #[must_use]
    pub fn waker(&self) -> UdpWake {
        UdpWake::new(Arc::clone(&self.waker))
    }

    /// Blocks until input, send readiness, a wake, or `timeout`, then starts
    /// a new receive turn.
    ///
    /// `None` waits with no timeout. It returns at once while the last turn
    /// left datagrams unread. A spurious return is harmless: the owner
    /// re-checks its deadline and waits again.
    ///
    /// # Errors
    ///
    /// `Io` when the poller fails for a reason other than a signal.
    pub fn wait(&mut self, timeout: Option<Duration>) -> Result<(), LinkIoError> {
        self.budget = MAX_DATAGRAMS_PER_TURN;
        if self.backlog {
            return Ok(());
        }
        match self.poll.poll(&mut self.events, timeout) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => return Ok(()),
            Err(error) => return Err(io_error(error)),
        }
        let mut writable = false;
        for event in &self.events {
            if event.token() == SOCKET {
                // An error event surfaces through the next `recv_from`.
                self.backlog |= event.is_readable() || event.is_error();
                writable |= event.is_writable();
            }
        }
        if writable {
            self.set_write_interest(false)?;
        }
        Ok(())
    }

    /// Records one failed read. It spends a slot of the turn's cap and keeps
    /// the backlog, so the next turn reads on at once, until the streak
    /// reaches [`MAX_RECV_ERROR_STREAK`].
    fn note_recv_error(&mut self) {
        self.budget = self.budget.saturating_sub(1);
        self.recv_errors = self.recv_errors.saturating_add(1);
        self.backlog = self.recv_errors < MAX_RECV_ERROR_STREAK;
    }

    fn set_write_interest(&mut self, want: bool) -> Result<(), LinkIoError> {
        if self.want_write == want {
            return Ok(());
        }
        let interest = if want {
            Interest::READABLE | Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        self.poll
            .registry()
            .reregister(&mut self.socket, SOCKET, interest)
            .map_err(io_error)?;
        self.want_write = want;
        Ok(())
    }
}

impl DatagramIo for UdpIo {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
        if self.budget == 0 {
            // Unread datagrams wait for the next turn, which starts at once.
            self.backlog = true;
            return Ok(None);
        }
        let mut buf = vec![0; RECV_BUFFER_BYTES];
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((len, from)) => {
                    self.recv_errors = 0;
                    self.budget = self.budget.saturating_sub(1);
                    buf.truncate(len);
                    return Ok(Some(DatagramEvent::Datagram {
                        from,
                        bytes: Bytes::from(buf),
                    }));
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    // Drained: the next datagram's readiness ends a wait.
                    self.recv_errors = 0;
                    self.backlog = false;
                    return Ok(None);
                }
                Err(error) => {
                    self.note_recv_error();
                    return Err(io_error(error));
                }
            }
        }
    }

    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
        match self.socket.send_to(transmit.bytes(), transmit.to()) {
            Ok(_) => Ok(SendOutcome::Sent),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                // The caller retries on its next turn; write readiness ends
                // the wait for that turn once the socket drains.
                self.set_write_interest(true)?;
                Ok(SendOutcome::WouldBlock)
            }
            Err(error) => Err(io_error(error)),
        }
    }
}

fn io_error(error: std::io::Error) -> LinkIoError {
    LinkIoError::Io(error.kind().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    // A failed read keeps the backlog, so datagrams behind it are read next
    // turn; a persistent failure stops after the streak instead of spinning.
    #[test]
    fn a_receive_error_keeps_reading_until_the_streak() {
        let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut io = UdpIo::bind(any).expect("bind udp");
        io.backlog = false;
        for streak in 1..MAX_RECV_ERROR_STREAK {
            io.note_recv_error();
            assert!(io.backlog, "case=keeps_backlog_after_{streak}");
        }
        assert_eq!(
            io.budget,
            MAX_DATAGRAMS_PER_TURN.saturating_sub(2),
            "case=errors_spend_the_cap"
        );
        io.note_recv_error();
        assert!(!io.backlog, "case=streak_waits_for_readiness");
    }
}
