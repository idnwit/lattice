# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1](https://github.com/idnwit/lattice/compare/lattice-deck-ui-v0.1.0...lattice-deck-ui-v0.1.1) - 2026-12-04

### Added

- *(ui)* keep the TTY / Visual mode in the pane state
- *(ui)* inline disabled reason for Test relay, Re-pin, add buttons
- *(ui)* inline action result for Push, Copy, Re-pin, ports
- *(ui)* interaction states on controls, rows and tabs
- *(ui)* add the Settings button at the worker rail bottom
- *(deck-ui)* add the Settings tab with the Connectivity page

### Fixed

- *(ui)* a selected rail entry rests on bg/2 with a fg/muted bar
- *(ui)* error border stays red while the field is focused
- *(ui)* keep the pane mode in the Workspace model, not a signal
- *(ui)* text field error border wins over hover
- *(ui)* secondary button hovers on bg/3
- *(ui)* keep action doc comments free of private links
- *(deck)* show a failed bind in the Status block, not relay.timeout
- *(ui)* show each Connectivity row's error; dim Re-pin without a pin
- *(ui)* keep the Home relay draft across row updates

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-ui-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz

### Other

- align docs with the merged network and layout work
- binaries as L0 leaves, one README per brick
