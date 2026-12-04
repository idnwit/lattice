# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-files-v0.1.0...lattice-files-v0.1.1) - 2026-12-04

### Fixed

- *(deck)* serialize every write to deck/settings.toml

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-files-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- binaries as L0 leaves, one README per brick
- *(worker)* one owner for worker files, one atomic write
- nest crates into zoomable subsystems per BRICKIE.md
