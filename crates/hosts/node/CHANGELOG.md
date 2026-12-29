# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-node-v0.1.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(pair)* add live pin runtime backend
- *(node)* publish peer rtt and add an async dialer
- *(node)* wake the owner on events, never on a fixed tick
- *(node)* start from a caller's config snapshot
- *(node)* read the relay from [relay] addr and expose conn rpc
- *(node)* add async inbound accept streams per the node contract
- *(net)* [**breaking**] add transport rpc pairing harness

### Fixed

- *(transport)* keep accepting after a bad stream
- *(node)* close accept cancel windows and review lows
- *(node)* drop the unused unbounded channel postcard read

### Other

- *(r6)* close out the first complete PoC milestone
- *(specs)* reconcile R6 specs and stale crate docs
- *(node)* bound owner loop complexity
- *(node)* prove a quic timer fires without a tick
- *(specs)* address r6 runtime spec review
- *(specs)* add relay, latticed, and log operations contracts
- *(node)* replace the 250 ms sequential call bound with a wake proof
