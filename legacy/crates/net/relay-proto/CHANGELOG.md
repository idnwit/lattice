# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-relay-proto-v0.1.0...lattice-relay-proto-v0.2.0) - 2026-12-04

### Added

- *(relay)* relay rtt sample, last answer and keepalive on demand
- *(relay)* link frame and session record codecs
- *(relay)* sign CANDIDATES for one receiver
- *(relay)* add the CANDIDATES peer control message

### Other

- *(relay)* move the client's relay answers to their own file
- *(relay)* [**breaking**] delete SignedCandidates; lists go only in records
- *(link)* move NetCore and virtual addresses into lattice-link

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-relay-proto-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- *(quic)* one relay retry timer, park the selector, host pins
- binaries as L0 leaves, one README per brick
- nest crates into zoomable subsystems per BRICKIE.md
