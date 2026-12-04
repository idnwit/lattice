# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-transport-v0.1.0...lattice-transport-v0.1.1) - 2026-12-04

### Added

- *(link)* the link handle, its port and bind; QuicTransport::start

### Other

- *(link)* mark d64 step 5 done and describe the handle

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-transport-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- *(quic)* one relay retry timer, park the selector, host pins
- binaries as L0 leaves, one README per brick
- nest crates into zoomable subsystems per BRICKIE.md
