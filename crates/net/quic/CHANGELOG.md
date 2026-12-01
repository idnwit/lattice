# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
