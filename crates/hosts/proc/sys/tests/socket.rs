//! Unix socket helper tests: mode, peer credentials, send, and poll.
#![cfg(unix)]

use lattice_proc_sys::{PollFd, PollFlags, bind_socket, peer_allowed, poll, send_nosignal};
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[test]
fn socket_mode_peer_send_and_poll() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("proc.sock");
    let listener = bind_socket(&path).expect("bind socket");
    let mode = std::fs::metadata(&path)
        .expect("socket metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "mode={mode:o}");
    assert!(
        listener.accept().is_err(),
        "listener must be nonblocking with no pending client"
    );

    let client = UnixStream::connect(&path).expect("connect");
    let mut fds = [PollFd::new(&listener, PollFlags::IN)];
    let ready = poll(&mut fds, Some(Duration::from_secs(1))).expect("poll listener");
    assert_eq!(ready, 1, "listener must be ready");
    let (server, _address) = listener.accept().expect("accept");
    assert!(peer_allowed(&server), "same-uid server side");
    assert!(peer_allowed(&client), "same-uid client side");

    assert_eq!(send_nosignal(&server, b"hello").expect("send"), 5);
    let mut buf = [0_u8; 5];
    let mut client_read = &client;
    client_read.read_exact(&mut buf).expect("read client");
    assert_eq!(&buf, b"hello");

    assert_eq!(send_nosignal(&client, b"ok").expect("send"), 2);
    let mut server_read = &server;
    let mut reply = [0_u8; 2];
    server_read.read_exact(&mut reply).expect("read server");
    assert_eq!(&reply, b"ok");
}
