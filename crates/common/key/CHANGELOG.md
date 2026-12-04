# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-key-v0.1.0...lattice-key-v0.1.1) - 2026-12-04

### Added

- *(key)* x25519 image of the node key and the link tag

### Other

- *(transport)* sign candidates with the node key, drop QUIC validation

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-key-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- binaries as L0 leaves, one README per brick
- nest crates into zoomable subsystems per BRICKIE.md
