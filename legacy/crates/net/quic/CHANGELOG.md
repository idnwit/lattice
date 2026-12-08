# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-quic-v0.1.0...lattice-quic-v0.2.0) - 2026-12-04

### Added

- *(link)* direct paths off and on, live
- *(link)* [**breaking**] home relay to none and back, live
- *(link)* list LAN candidates with if-addrs in the socket shell
- *(quic)* [**breaking**] run QUIC only over link peers
- *(link)* ping held peers in session records; relay statuses and reach
- *(link)* the link handle, its port and bind; QuicTransport::start

### Fixed

- *(quic)* close an inbound handshake at handshake_deadline
- *(quic)* reserve 16 inbound slots for trusted link peers
- *(quic)* hold the link peer from the first packet until the drain
- *(quic)* cap inbound connections per link peer and in total
- *(quic)* keyed 16-byte connection ids instead of quinn's hashed ones

### Other

- *(quic)* direct off from LinkConfig holds from bind
- *(quic)* test relay and relay rtt over a real relay
- *(quic)* keep relay-intent tests on the relay behind NATs
- *(quic)* relay, punched direct and back, under one QUIC connection
- *(link)* [**breaking**] drop unused handle and harness items; split ping_tick
- *(link)* drop a cookie reply from another address
- *(link)* mark d64 step 5 done and describe the handle
- *(link)* build the node's core without naming the session entropy
- *(link)* move the socket shell into lattice-link
- *(link)* move NetCore and virtual addresses into lattice-link

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-quic-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Fixed

- *(quic)* keep the pto warp clear of the idle timer

### Other

- *(quic)* drop the quinn-proto fork for a pto warp
- align docs with the merged network and layout work
- *(quic)* use the README as the crate docs
- *(quic)* one relay retry timer, park the selector, host pins
- binaries as L0 leaves, one README per brick
- *(quic)* layer the crate, one handle layer, push reads
- nest crates into zoomable subsystems per BRICKIE.md
