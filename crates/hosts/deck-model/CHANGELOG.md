# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-model-v0.1.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(deck)* open a session or a tab in its own window ([#195](https://github.com/idnwit/lattice/pull/195))
- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(apps)* select by multi press and settle the copy rules
- *(view-tree)* add the TerminalView widget
- *(deck)* force kill a tab from its menu and chord
- *(deck)* show worker CPU, RAM and disk in a compact widget
- *(view-tree)* add TreeRow widget for native file tree rendering
- *(deck)* wire project and workspace rename and close RPCs
- *(stats)* add dev.lattice.stats app and wire worker card meters
- *(deck)* wire 1.1 viewers and terminal package
- *(deck)* render terminal view and route input
- *(app-sdk)* add view-tree and input v1 contracts
- *(deck)* open apps from the picker into sessions
- *(deck)* create and select sessions in the tree
- *(deck)* add project tree and create-project dialog
- *(deck)* render and wire the add-worker surface
- *(deck)* bind pinned workers live and wire add-worker
- *(deck-session)* sequence confirmed app creation
- *(deck-model)* device-local add-worker surface
- *(deck-model)* track confirmed project snapshots
- *(deck-session)* replicate platform state
- *(deck-model)* project confirmed project trees
- *(workspace)* bind sessions to projects per wspc-41
- *(deck)* derive render scope, extension order, and viewer policy
- *(deck)* replace the nsh harness with the gpui deck binary
- *(deck)* record host refusals and unavailable viewers in deck model
- *(deck)* align deck model with ui feedback and workspace specs
- *(hosts)* add sans-IO deck model

### Fixed

- *(deck)* release an ended drag to its own node and worker
- *(deck)* restore config when live pin fails
- *(deck)* clear detached viewer trees and wake on chrome input
- *(deck)* clear the unavailable viewer flag on an incompatible tree
- *(deck)* show the failed placeholder when a viewer load fails

### Other

- *(r6)* close out the first complete PoC milestone
- *(deck)* share model and viewers across sessions
- *(deck-model)* exercise unknown project rows
- *(specs)* pin canonical manifest, cache bounds, and create project
- *(deck)* cover session and fragment metadata in shell frames
