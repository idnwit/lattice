# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/idnwit/lattice/compare/lattice-deck-v0.1.0...lattice-deck-v0.2.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(deck)* open a session or a tab in its own window ([#195](https://github.com/idnwit/lattice/pull/195))
- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(install)* install, pair, and run Lattice with one command
- *(deck)* name new tabs after animals
- *(deck)* gate viewer clipboard writes to the focused pane
- *(latticed)* serve intent channels without dropping inputs
- *(deck)* force kill a tab from its menu and chord
- *(deck)* store shortcuts in shortcuts.toml
- *(deck)* wire project and workspace rename and close RPCs
- *(stats)* add dev.lattice.stats app and wire worker card meters
- *(deck)* embed built-in files app package
- *(apps)* gate viewer settings and query on manifest
- *(deck)* compile 1.3.0 viewers on the async engine
- *(deck)* bundle OpenMono fonts and remove legacy tree
- *(deck)* wire 1.1 viewers and terminal package
- *(deck)* open apps from the picker into sessions
- *(deck)* create and select sessions in the tree
- *(deck)* add project tree and create-project dialog
- *(deck)* write local structured logs
- *(deck)* render and wire the add-worker surface
- *(deck)* bind pinned workers live and wire add-worker
- *(deck-session)* replicate platform state
- *(deck)* read the relay from config.toml, --relay overrides it
- *(deck)* dial the paired worker over lattice-node
- *(workspace)* bind sessions to projects per wspc-41
- *(deck)* run the demo through the worker app runtime
- *(deck)* select viewers by package id and fetch missing ones by hash
- *(deck)* replace the nsh harness with the gpui deck binary
- *(deck)* align deck model with ui feedback and workspace specs
- *(deck)* add temporary Linux deck harness with mock viewer feed

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(deck)* keep the screen updating during a burst of keys
- *(deck)* release an ended drag to its own node and worker
- *(deck)* report a clipboard write without reading it back
- *(deck)* back up a damaged shortcuts file before writing
- *(deck)* enable text rendering on macOS
- *(stats)* keep demo worker ready future alive across park
- *(deck-gpui)* align deck UI with design system
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(deck)* map CLI usage errors to deck.usage
- *(deck)* document deck ops and stabilize logging tests
- *(deck)* restore config when live pin fails
- *(deck)* box the unbound binding state
- *(deck)* shut the node down from the app quit hook
- *(deck)* bound the deck cache, compile off the owner, serve pkg.get
- *(deck)* show a lost or failed demo worker as offline

### Other

- *(deck)* move the workspace action key to its own module
- keep platform builds from evicting the test caches
- build and package platform binaries
- *(deck)* use wall-clock deadline in wait helper
- *(deck)* verify two-field --version output per DK-21
- *(r6)* close out the first complete PoC milestone
- *(deck)* share model and viewers across sessions
- *(specs)* pin canonical manifest, cache bounds, and create project
- *(net)* [**breaking**] rebuild transport greenfield
- [**breaking**] rewrite specs on the simplified networking stack ([#66](https://github.com/idnwit/lattice/pull/66))
