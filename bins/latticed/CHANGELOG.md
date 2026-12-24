# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/latticed-v0.1.0...latticed-v0.2.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(latticed)* serve intent channels without dropping inputs
- *(apps)* sample disk usage in the stats app
- *(stats)* add dev.lattice.stats app and wire worker card meters
- *(deck)* embed built-in files app package
- *(worker)* wire latticed-proc daemon and process host
- *(deck)* wire 1.1 viewers and terminal package
- *(app-runtime)* recover pane instances across restart
- *(app-runtime)* persist the workspace tree across restarts
- *(app-runtime)* create projects beneath the worker roots
- *(node)* wake the owner on events, never on a fixed tick
- *(node)* start from a caller's config snapshot
- *(latticed)* add the worker daemon binary

### Fixed

- *(deck-gpui)* align deck UI with design system
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(app-runtime)* harden durable store writes
- *(latticed)* prune a deck's connection when it ends
- *(app-runtime)* run project folder checks off the owner loop

### Other

- *(r6)* close out the first complete PoC milestone
- *(latticed)* keep the deck node across the worker restart
- *(latticed)* document the durable workspace store and worker roots
- *(latticed)* cover store and root startup failures
- *(net)* [**breaking**] rebuild transport greenfield
- [**breaking**] rewrite specs on the simplified networking stack ([#66](https://github.com/idnwit/lattice/pull/66))
