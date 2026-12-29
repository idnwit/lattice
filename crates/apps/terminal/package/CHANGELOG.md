# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-terminal-package-v0.1.0) - 2026-12-29

### Added

- *(apps)* select by multi press and settle the copy rules
- *(apps)* scroll, select, and copy in the terminal viewer
- *(apps)* answer terminal queries and add kitty keyboard flags
- *(apps)* gate viewer settings and query on manifest
- *(terminal)* add terminal app guests and package

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(apps)* select the press cell when a drag leaves the grid
- *(apps)* end a drag and release buttons when the release is lost

### Other

- *(apps)* regenerate the terminal package
- *(scripts)* regenerate packages through cargo gc
- *(terminal)* optimize state_delta batching and v2 compression
