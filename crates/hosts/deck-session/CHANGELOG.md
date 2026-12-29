# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-session-v0.1.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(deck)* gate viewer clipboard writes to the focused pane
- *(apps)* scroll, select, and copy in the terminal viewer
- *(deck)* force kill a tab from its menu and chord
- *(deck)* show worker CPU, RAM and disk in a compact widget
- *(deck)* wire project and workspace rename and close RPCs
- *(stats)* add dev.lattice.stats app and wire worker card meters
- *(apps)* gate viewer settings and query on manifest
- *(worker)* wire latticed-proc daemon and process host
- *(deck)* wire 1.1 viewers and terminal package
- *(app-sdk)* add view-tree and input v1 contracts
- *(deck)* open apps from the picker into sessions
- *(deck)* create and select sessions in the tree
- *(deck)* add project tree and create-project dialog
- *(deck)* bind pinned workers live and wire add-worker
- *(deck-session)* sequence confirmed app creation
- *(deck-session)* add typed platform RPC client
- *(deck-session)* replicate platform state
- *(deck-session)* rebind a session on a re-dialed connection
- *(workspace)* bind sessions to projects per wspc-41
- *(deck)* select viewers by package id and fetch missing ones by hash
- *(deck)* pass focus and project to viewers and attach extension-only
- *(deck)* add deck session binding bridges to replicas and intents

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(apps)* end a drag and release buttons when the release is lost
- *(deck)* refuse intents when no stream is left for a channel
- *(deck)* send each intent at once so slow links keep input
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(deck-session)* recover failed platform replicas
- *(deck-session)* resume the retained replica when resubscribing
- *(deck)* bound the deck cache, compile off the owner, serve pkg.get
- *(deck)* clear detached viewer trees and wake on chrome input
- *(deck)* show the failed placeholder when a viewer load fails
- *(deck)* show the failed placeholder when a viewer render traps
- *(deck)* resubscribe instance state when an instance is live again

### Other

- *(hosts)* wait for the broker thread in the intent stream tests
- *(scripts)* regenerate packages through cargo gc
- *(deck-session)* wait for reopened links after rebind
- *(r6)* close out the first complete PoC milestone
- *(deck)* share model and viewers across sessions
- *(deck-session)* note rebind leaves workspace and projects to wp7
- *(deck)* prove the viewer trap budget stops re-creation
- *(deck)* base the viewer failure placeholder on viewer readiness
- *(deck)* add render-trap viewer fixture and ignored trap test
- *(specs)* pin canonical manifest, cache bounds, and create project
- *(deck)* run the demo end to end over an in-memory connection
