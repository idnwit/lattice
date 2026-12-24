# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-reliable-quic-v0.1.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(reliable-quic)* re-dial unreachable dials and let connect wait
- *(link)* report the selected chain's smoothed rtt
- *(transport)* ring an owner wake hook on quic facade activity
- *(net)* [**breaking**] add transport rpc pairing harness

### Fixed

- *(transport)* close active QUIC connection on unpin
- *(reliable-quic)* resolve and prune connects waiting for a re-dial
- *(reliable-quic)* keep the answer of a dropped stream read
- *(node)* close accept cancel windows and review lows
- *(reliable-quic)* keep connections for cancelled accept waiters

### Other

- *(reliable-quic)* extract the established inbound lookup
- *(node)* replace the 250 ms sequential call bound with a wake proof
- *(net)* [**breaking**] rebuild transport greenfield
