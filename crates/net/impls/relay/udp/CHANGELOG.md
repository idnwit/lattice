# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-relay-udp-v0.1.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(relay)* add a non-busy udp relay loop shared by the cli
- *(net)* [**breaking**] add transport rpc pairing harness

### Fixed

- *(relay)* bound datagrams per relay loop turn

### Other

- *(node)* prove a quic timer fires without a tick
- *(relay)* rename relay protocol crate to lattice-relay-proto
- *(net)* [**breaking**] rebuild transport greenfield
