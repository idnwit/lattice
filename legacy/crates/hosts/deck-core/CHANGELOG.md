# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-deck-core-v0.1.0...lattice-deck-core-v0.2.0) - 2026-12-04

### Added

- *(deck)* keep the active worker in a pure state
- *(deck)* model the connectivity status block
- *(deck)* write relay and direct from the settings editor
- *(link)* [**breaking**] home relay to none and back, live
- *(quic)* [**breaking**] run QUIC only over link peers
- *(link)* the link handle, its port and bind; QuicTransport::start

### Fixed

- *(deck)* show a failed bind in the Status block, not relay.timeout
- *(deck)* name the register retry on a relay.timeout row
- *(deck)* serialize every write to deck/settings.toml
- *(deck)* keep the home registration when only the relay text changes
- *(deck)* no Test relay result row with relay none

### Other

- *(deck-core)* move the relay none Status tests to their own file

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-core-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- *(deck-core)* run a terminal and a restart over the relay end to end
- align docs with the merged network and layout work
- binaries as L0 leaves, one README per brick
