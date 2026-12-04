# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-deck-v0.1.0...lattice-deck-v0.2.0) - 2026-12-04

### Added

- *(deck)* tabs follow their worker across a switch
- *(deck)* a rail click switches the active worker
- *(ui)* keep the TTY / Visual mode in the pane state
- *(ui)* inline action result for Push, Copy, Re-pin, ports
- *(ui)* interaction states on controls, rows and tabs
- *(deck)* bind ⌘⇧S to toggle the Settings scope
- *(deck)* wire Settings › Connectivity into the deck
- *(link)* [**breaking**] home relay to none and back, live
- *(quic)* [**breaking**] run QUIC only over link peers
- *(link)* ping held peers in session records; relay statuses and reach
- *(deck)* the link trusts the paired workers
- *(link)* the link handle, its port and bind; QuicTransport::start

### Fixed

- *(ui)* keep the pane mode in the Workspace model, not a signal
- *(deck)* move the dial path's pin I/O to the blocking pool
- *(deck)* resolve the home relay off the connectivity owner's loop
- *(deck)* keep the Settings view across workspace changes
- *(deck)* rework the connectivity owner as a sans-IO core
- *(deck)* show a failed bind in the Status block, not relay.timeout
- *(ui)* show each Connectivity row's error; dim Re-pin without a pin

### Other

- *(deck)* a press on the active rail entry keeps Settings open
- *(pair)* a switch drops the old worker's tabs
- *(deck)* cover the Settings draft, ⌘⇧S, direct and Re-pin headless

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-v0.1.0) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz
- *(deck)* reattach running worker instances as tabs, log to stderr

### Other

- *(deck)* bound the link command queue (M2.15 step 5)
- *(quic)* one relay retry timer, park the selector, host pins
- binaries as L0 leaves, one README per brick
