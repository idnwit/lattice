# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-relay-v0.1.1...lattice-relay-v0.2.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(relay)* publish a container image with every release
- *(relay)* add the lattice-relay binary

### Fixed

- *(deck-gpui)* align deck UI with design system
- *(relay)* flush the log before exiting on entropy failure

### Other

- *(relay)* version relay crates above their legacy tags
- *(net)* [**breaking**] rebuild transport greenfield
- [**breaking**] rewrite specs on the simplified networking stack ([#66](https://github.com/idnwit/lattice/pull/66))
