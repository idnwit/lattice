# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-wasm-engine-v0.1.0) - 2026-12-29

### Added

- *(apps)* scroll, select, and copy in the terminal viewer
- *(apps)* sample disk usage in the stats app
- *(host)* wire api 1.4.0 timer host and periodic tick driver
- *(apps)* gate viewer settings and query on manifest
- *(app-runtime)* wire 1.3.0 async runners into worker host
- *(deck)* compile 1.3.0 viewers on the async engine
- *(wasm-engine)* add async 1.3 runner engine and host ports
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(worker)* wire latticed-proc daemon and process host
- *(deck)* wire 1.1 viewers and terminal package
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(hosts)* add wasm runtime engine and demo guests

### Fixed

- *(proc)* leave input queue room for typed input
- *(app-host)* commit failed reconnect state before daemon loss
- *(wasm-engine)* expand 1.3 viewer coverage and split module
- *(wasm-engine)* simplify async runner guest error handling
- *(wasm-engine)* harden async host ports and runner cancellation
- *(app-sdk)* keep frozen 1.0 closure with opt-in async feature
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(hosts)* tighten wasm engine resource classification

### Other

- *(wasm-engine)* cache compiled components on disk
- *(scripts)* regenerate packages through cargo gc
- *(specs)* correct 1.3 async wiring specs and citations
- *(wasm-engine)* refresh async fixtures and add capability regressions
- *(specs)* define R9 process, capability, and recovery contracts
- *(hosts)* prove wasm epoch lifetime exactly
