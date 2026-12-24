# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-link-contract-v0.1.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(link)* report the selected chain's smoothed rtt
- *(net)* [**breaking**] add transport rpc pairing harness
- *(link)* direct paths off and on, live
- *(link)* test the home relay on demand
- *(link)* relay rtt and last answer in RelayStatus
- *(link)* [**breaking**] home relay to none and back, live
- *(link)* list LAN candidates with if-addrs in the socket shell
- *(link)* select paths and punch to direct over candidate lists
- *(link)* ping held peers in session records; relay statuses and reach
- *(link)* the link handle, its port and bind; QuicTransport::start
- *(link)* noise_ik sessions, link peers and the dial flow in LinkCore

### Fixed

- *(transport)* close active QUIC connection on unpin
- *(link)* direct off ends unconfirmed direct handshakes
- *(link)* end a pending relay test when the home relay changes
- *(link)* a new direct address becomes current on its sealed PONG
- *(link)* keep direct paths off forged input and bound punch state
- *(link)* leave IPv6 link-local out of LAN candidates
- *(link)* an UNKNOWN_INDEX on a direct path moves to the relay
- *(quic)* reserve 16 inbound slots for trusted link peers
- *(link)* a wake re-registers; port the recovery scenarios to linkcore
- *(link)* queue quic held behind confirms instead of one slot
- *(quic)* hold the link peer from the first packet until the drain
- *(link)* serve the proven share from a paced round-robin queue
- *(link)* refuse a core whose entropy gives no boot id
- *(link)* dead keys admit no QUIC and open no record between ticks
- *(link)* evict only for an unheld peer, and no trusted one for nothing
- *(link)* a direct address belongs to the newest peer from it
- *(link)* report a learned relay id only through that relay
- *(link)* a dial fails relay.id_mismatch or transport.unreachable only
- *(link)* a late confirmation never lowers the replay guard

### Other

- *(net)* [**breaking**] rebuild transport greenfield
- [**breaking**] rewrite specs on the simplified networking stack ([#66](https://github.com/idnwit/lattice/pull/66))
- release
- *(link)* split dead direct paths out of the ping tick
- *(link)* mark d64 step 7 and M2.5 done
- *(link)* one join for handshake and punched paths
- *(link)* path death, current liveness and packets on the current path
- *(link)* holds is a test view; test it in the link crate
- *(link)* [**breaking**] drop unused handle and harness items; split ping_tick
- *(link)* [**breaking**] delete NetCore and the virtual addresses
- *(link)* drop a cookie reply from another address
- *(link)* add harness frames, MemRelay and UdpRelay
- *(link)* mark d64 step 5 done and describe the handle
- *(link)* build the node's core without naming the session entropy
- *(link)* mark d64 step 4 done and describe the socket shell
- *(link)* move the socket shell into lattice-link
- *(link)* index direct paths so no INIT or datagram scans the peers
- *(link)* step the wall clock back, then rekey and check a replay
- *(link)* count the trusted share in Work, not a budget view
- *(link)* private fields on sessions, hellos, origins and calls
- *(link)* split the session crypto into lattice-link-session
- *(link)* d64 step 3 status, the README and the budget question
- *(link)* the link API by hand and a restarted initiator
- *(link)* handshake, DoS, dial and session-life invariants on the pipe
- *(link)* crypto vector, handshake messages, shares and peer pool
- *(link)* add snow and chacha20poly1305 behind step-3 crypto bans
- *(link)* move NetCore and virtual addresses into lattice-link
