use super::*;
use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, Transmit};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

/// Hang backstop for a wait that an event must end; never a latency bound.
const BACKSTOP: Duration = Duration::from_secs(10);
/// Lead time before the other thread acts, so the owner is already blocked.
const LEAD: Duration = Duration::from_millis(50);

fn loopback() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

/// Drains the first turn's backlog, so the next wait really blocks.
fn settled() -> UdpIo {
    let mut io = UdpIo::bind(loopback()).expect("bind udp");
    io.wait(Some(Duration::ZERO)).expect("first turn");
    while io.try_recv().expect("drain").is_some() {}
    io
}

fn received(io: &mut UdpIo) -> usize {
    let mut count = 0_usize;
    while let Some(event) = io.try_recv().expect("recv") {
        assert!(
            matches!(event, DatagramEvent::Datagram { .. }),
            "case=datagram"
        );
        count = count.saturating_add(1);
    }
    count
}

#[test]
fn binds_nonblocking_udp_socket() {
    let mut io = UdpIo::bind(loopback()).expect("bind udp");
    assert_eq!(io.local_addr().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert!(
        io.try_recv().expect("poll empty").is_none(),
        "case=empty_nonblocking"
    );
}

#[test]
fn an_idle_wait_runs_to_its_timeout() {
    let mut io = settled();
    let started = Instant::now();
    io.wait(Some(LEAD)).expect("wait");
    assert!(started.elapsed() >= LEAD, "case=no_early_return");
    assert_eq!(received(&mut io), 0, "case=nothing_received");
}

// LD-13: only a datagram can end a wait without a timeout here.
#[test]
fn a_datagram_ends_a_wait_without_timeout() {
    let mut io = settled();
    let to = io.local_addr();
    let sender = thread::spawn(move || {
        thread::sleep(LEAD);
        let peer = UdpSocket::bind(loopback()).expect("peer");
        peer.send_to(b"ping", to).expect("send");
    });
    let backstop = io.waker();
    let guard = thread::spawn(move || {
        thread::sleep(BACKSTOP);
        backstop.wake();
    });
    let started = Instant::now();
    io.wait(None).expect("wait");
    assert!(started.elapsed() < BACKSTOP, "case=woken_by_datagram");
    assert_eq!(received(&mut io), 1, "case=datagram_delivered");
    sender.join().expect("sender");
    drop(guard);
}

// LD-13: a command rings the wake and ends a wait without a timeout.
#[test]
fn a_wake_from_another_thread_ends_a_wait() {
    let mut io = settled();
    let wake = io.waker();
    let ringer = thread::spawn(move || {
        thread::sleep(LEAD);
        wake.wake();
    });
    io.wait(None).expect("wait");
    ringer.join().expect("ringer");
    assert_eq!(received(&mut io), 0, "case=wake_is_not_input");
}

// LD-25: a flood yields at most one turn's cap, and the rest follows at once.
#[test]
fn a_flood_is_received_in_capped_turns() {
    let mut io = settled();
    let flood = MAX_DATAGRAMS_PER_TURN.saturating_add(10);
    let peer = UdpSocket::bind(loopback()).expect("peer");
    for _ in 0..flood {
        peer.send_to(b"x", io.local_addr()).expect("send");
    }
    io.wait(Some(BACKSTOP)).expect("readable");
    assert_eq!(received(&mut io), MAX_DATAGRAMS_PER_TURN, "case=first_turn");
    let started = Instant::now();
    io.wait(None).expect("backlog turn");
    assert!(started.elapsed() < BACKSTOP, "case=backlog_never_blocks");
    assert_eq!(received(&mut io), 10, "case=second_turn");
}

#[test]
fn sends_reach_the_peer() {
    let mut io = settled();
    let peer = UdpSocket::bind(loopback()).expect("peer");
    let transmit = Transmit::new(
        peer.local_addr().expect("peer addr"),
        Bytes::from_static(b"ping"),
    );
    assert_eq!(
        io.try_send(&transmit).expect("send"),
        lattice_link_contract::SendOutcome::Sent
    );
    peer.set_read_timeout(Some(BACKSTOP)).expect("timeout");
    let mut buf = [0_u8; 8];
    let (len, _) = peer.recv_from(&mut buf).expect("recv");
    assert_eq!(buf.get(..len), Some(&b"ping"[..]), "case=bytes");
}
