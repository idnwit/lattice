# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/latticed-v0.1.0...latticed-v0.2.0) - 2026-12-04

### Added

- *(link)* [**breaking**] home relay to none and back, live
- *(quic)* [**breaking**] run QUIC only over link peers
- *(link)* ping held peers in session records; relay statuses and reach
- *(latticed)* the link trusts the paired decks
- *(link)* the link handle, its port and bind; QuicTransport::start

### Other

- *(link)* mark d64 step 5 done and describe the handle

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/latticed-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- *(quic)* one relay retry timer, park the selector, host pins
- binaries as L0 leaves, one README per brick
