# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-app-runtime-v0.1.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(latticed)* serve intent channels without dropping inputs
- *(latticed)* force kill a tab with workspace.tab.kill
- *(apps)* sample disk usage in the stats app
- *(workspace)* implement rename, close, kill, and remove RPCs
- *(host)* wire api 1.4.0 timer host and periodic tick driver
- *(files)* add read-only project file tree app
- *(latticed)* reconnect to latticed-proc with backoff
- *(app-runtime)* wire 1.3.0 async runners into worker host
- *(app-runtime)* add async fs/net providers and permission wrappers
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(worker)* wire latticed-proc daemon and process host
- *(deck)* wire 1.1 viewers and terminal package
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(app-sdk)* add view-tree and input v1 contracts
- *(app-runtime)* recover pane instances across restart
- *(app-runtime)* persist the workspace tree across restarts
- *(app-runtime)* create projects beneath the worker roots
- *(app-runtime)* serve the durable project store and project.create
- *(app-runtime)* serve the worker /workspace and its workspace methods
- *(workspace)* bind sessions to projects per wspc-41
- *(hosts)* add the worker app runtime over provisioning and reconcile

### Fixed

- *(proc)* leave input queue room for typed input
- *(apps)* drop terminal query replies when input is full
- *(deck)* send each intent at once so slow links keep input
- *(app-runtime)* preserve safe engine error diagnostics
- *(app-runtime)* align read-text refusals with open
- *(app-runtime)* drive 1.3 async runners on a dedicated thread
- *(wasm-engine)* simplify async runner guest error handling
- *(app-runtime)* harden async fs and net providers
- *(app-runtime)* harden async providers and 1.3 fail-closed wiring
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(app-runtime)* correct close retry cancellation and backoff
- *(app-runtime)* retry instance recovery timers and closes
- *(app-runtime)* make instance recovery transactional
- *(app-runtime)* harden durable store writes
- *(app-runtime)* keep a pulled fetch when the runtime pump fails
- *(app-runtime)* bound the project store read before parsing
- *(app-runtime)* run project folder checks off the owner loop
- *(app-runtime)* draw a fresh /instances incarnation per runtime
- *(app-runtime)* make workspace detach the only im-12 trigger
- *(app-runtime)* close on the last placement and retry entropy

### Other

- *(apps)* do not time wasm compile while provisioning a terminal
- *(apps)* press Enter to run shell lines in process wiring
- *(latticed)* kill a tab of several instances, fix a racy wait
- *(app-runtime)* cover async runtime and provider regressions
- *(r6)* close out the first complete PoC milestone
- *(deck)* share model and viewers across sessions
- *(app-runtime)* wait for provisioning before instance.create
