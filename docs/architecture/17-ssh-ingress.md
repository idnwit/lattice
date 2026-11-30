# 17 — Embedded SSH and ingress

Status: draft
Owns: the SSH server inside `latticed`, the SSH grant, the deck `ssh-proxy`, and the ingress node.
Tunnel model and principals: [16-tunnel.md](16-tunnel.md). App entry point: [../caps/ide.md](../caps/ide.md). User-visible behavior: [specs/08-ide-access.md](../specs/08-ide-access.md). Decision: D60.

## Embedded SSH

1. `latticed` embeds an SSH server built on `russh` (owner decision).
2. It never listens on TCP. It accepts connections only through the tunnel target `Internal{ssh}`.
3. Authentication is the tunnel: the peer is a paired device that holds the SSH grant. No keys to copy.
4. TBD: which SSH auth method does the server offer to the client (`none`)? The tunnel already authenticated the device.
5. Required channels and subsystems: `exec`, `shell`, `sftp`, and `direct-tcpip` (VS Code Remote needs it).
6. SSH sessions run as the user that runs `latticed`.
7. `shell` and `exec` processes run under `latticed-proc`, like terminal PTYs.
8. When the SSH channel is lost, the shell gets `SIGHUP`. This includes a `latticed` restart, which drops every SSH channel.
9. Surviving a restart is a non-goal for SSH sessions: an IDE reconnects. TBD: a reattach feature later?
10. TBD: which journal holds an SSH session's processes, given that every process belongs to an instance (04-worker.md)? An internal process-less instance per SSH session?
11. TBD: may `direct-tcpip` reach any host, or only worker loopback?
12. TBD: does `sftp` go through `LocalFs` (14-fs.md) with a project scope, or see the whole file system as SSH does?
13. `russh` is reached only through one wrapper crate, `worker/ssh` (proposal), with a `deny.toml` `wrappers` entry (18-capabilities.md › Crates (proposal)).

## SSH grant

1. The worker stores the SSH grant per device: one entry per NodeId, in its data dir.
2. A deck sets it with the action `grant_ssh{device}` and clears it with `revoke_ssh{device}` on a worker stream. TBD: the stream (`worker/devices`?), and the device list after M2.6?
3. The worker checks the grant on every `TunnelOpen` to `Internal{ssh}` (16-tunnel.md › Principals).
4. Trust model: the grant guards against apps, not against a paired deck. A paired deck can already open a terminal; the grant keeps an app or an unattended deck from opening SSH without the user's answer.
5. Removing the device from the account removes its grant (specs/01-pairing.md, rule 21).

## Deck `ssh-proxy`

1. The deck writes `~/.ssh/lattice_config` and adds one `Include` line to `~/.ssh/config`.
2. `lattice_config` holds `Host *.lattice` with `ProxyCommand <deck-bin> ssh-proxy %h`.
3. `ssh-proxy` is the deck's one CLI subcommand: a narrow exception to D53 (owner decision).
4. It reaches the running deck through a new deck control socket (specs/11-control-socket.md). Then it becomes the `DeckStdio` listener: stdin and stdout are the tunnel connection.
5. The deck maps `<worker>.lattice` to a paired worker and opens a stream to `Internal{ssh}` with its device principal.
6. TBD: exact deck binary name and path in the `ProxyCommand`?
7. TBD: `Include` placement edge cases (a `Host` or `Match` block before it, a read-only or managed `~/.ssh/config`)?
8. TBD: path, framing, and peer check of the deck control socket?

## Ingress

An **ingress** is a node role: a peer paired like a deck, with its own role in the device list.

1. It accepts public TCP on an allocated port and splices each connection to a tunnel stream (16-tunnel.md › Wire).
2. Plain TCP passthrough only (owner decision). No SNI routing, no TLS termination, no ACME.
3. A public port opens only after explicit user confirmation. No app can open one.
4. It may open only `Tcp` loopback ports the user exposed to it. Never `Internal{ssh}`, never an instance capability.
4a. A deck exposes a port with the action `expose{prj, port, ingress}` and revokes it with `unexpose{prj, port, ingress}`. The worker stores exposures in its data dir. TBD: which stream carries these actions, and the UI (design-change.md)?
4b. An ingress never receives the user content key, Doc logs, snapshots, blobs, or any stream. Its connection carries only tunnel streams (03-identity-security.md › Content key).
4c. An ingress connection may stamp only its own device principal (18-capabilities.md › Principals).
5. The relay cannot do this: it forwards opaque QUIC over UDP only (01-transport.md).
6. TBD: who hosts an ingress? Co-located with a self-hosted relay?
7. TBD: port allocation range?
8. TBD: access control for public ports (allowlist of source addresses, expiry)?
9. TBD: how is the ingress role encoded in the device list (03-identity-security.md)?

### Security note

1. An ingress and the public network see whatever the service sends. For plain HTTP that is plaintext.
2. Inside Lattice, bytes between ingress and worker are E2E encrypted by QUIC. Outside, they are not.
3. A service that needs confidentiality must bring its own TLS. The ingress never holds its keys.
4. Anyone on the internet can connect to a public port. The service must authenticate its users itself.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. `Internal{ssh}` opens only for a device with the SSH grant. Check: test `ssh_without_grant_is_reset`.
2. The SSH server never binds a TCP socket. Check: test `latticed_binds_no_ssh_tcp_port`.
3. A lost SSH channel sends `SIGHUP` to its shell. Check: test `a_lost_ssh_channel_hangs_up_its_shell`.
4. An ingress opens only exposed loopback ports. Check: test `an_ingress_cannot_open_ssh_or_unconfirmed_ports` (16-tunnel.md).
5. An ingress never receives the content key. Check: test `an_ingress_never_receives_the_content_key`.
6. An `unexpose` closes the port to the ingress for new connections at once. Check: test `unexpose_refuses_new_ingress_connections`.
