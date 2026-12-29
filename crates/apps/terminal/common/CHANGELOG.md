# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-terminal-common-v0.1.0) - 2026-12-29

### Added

- *(apps)* select by multi press and settle the copy rules
- *(apps)* scroll, select, and copy in the terminal viewer
- *(terminal)* add terminal app guests and package

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(apps)* keep repainted lines joined and report lost copies at once
- *(apps)* select the press cell when a drag leaves the grid
- *(apps)* end a drag and release buttons when the release is lost
- *(apps)* keep copied text correct and never lose a copy silently
- *(apps)* load terminal state without the screen fields
- *(apps)* drop terminal query replies when input is full

### Other

- *(terminal)* optimize state_delta batching and v2 compression
