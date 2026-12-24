# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-app-guest-v0.1.0...lattice-app-guest-v0.1.1) - 2026-12-24

### Added

- *(apps)* scroll, select, and copy in the terminal viewer
- *(apps)* sample disk usage in the stats app
- *(app-sdk)* add api 1.4.0 timer capability and guest time
- *(app-sdk)* add 1.3 async capabilities and futures guest sdk
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(app-sdk)* add view-tree and input v1 contracts
- *(apps)* add the lattice-app-guest guest sdk crate

### Fixed

- *(app-sdk)* gate 1.2 guest WIT bindings behind opt-in v1_2 feature
- *(app-sdk)* make guest async handles chunked and cancel-safe
- *(app-sdk)* keep frozen 1.0 closure with opt-in async feature
- *(app-sdk)* harden fs-read confinement and 1.2 routing

### Other

- *(apps)* document dependency renaming in the guest sdk readme
