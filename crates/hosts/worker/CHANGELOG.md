# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-worker-v0.1.0...lattice-worker-v0.1.1) - 2026-12-04

### Added

- *(worker)* refuse deleting a non-empty workspace or session
- *(worker)* shared ui tree with typed actions in workspaces.toml
- *(latticed)* the link trusts the paired decks

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-worker-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz
- *(proc)* keep latticed-proc state in regions and upgrade in place

### Other

- *(worker)* latticed ends when its proc connection ends
- binaries as L0 leaves, one README per brick
