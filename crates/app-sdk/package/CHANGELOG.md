# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-app-package-v0.1.0) - 2026-12-29

### Added

- *(apps)* sample disk usage in the stats app
- *(app-sdk)* add api 1.4.0 timer capability and guest time
- *(app-sdk)* add 1.3 async capabilities and futures guest sdk
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(deck)* wire 1.1 viewers and terminal package
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(app-sdk)* add the pkg fetch deadline and inventory length precheck
- *(app-sdk)* add canonical pkg rpc payloads to the package contract
- *(app-sdk)* add the package contract crate

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(app-sdk)* run package checks in mf table order

### Other

- *(app-package)* split manifest and package wire modules
