# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-v0.1.0...lattice-v0.2.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(install)* install, pair, and run Lattice with one command
- *(pair)* set the relay and the node name from the CLI
- *(node)* publish peer rtt and add an async dialer
- *(relay)* add a non-busy udp relay loop shared by the cli
- *(node)* add async inbound accept streams per the node contract
- *(net)* [**breaking**] add transport rpc pairing harness

### Fixed

- *(deck-gpui)* align deck UI with design system

### Other

- *(cli)* parse lattice arguments with clap
- *(relay)* rename relay protocol crate to lattice-relay-proto
- *(net)* [**breaking**] rebuild transport greenfield
- [**breaking**] rewrite specs on the simplified networking stack ([#66](https://github.com/idnwit/lattice/pull/66))
