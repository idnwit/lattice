# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-demo-package-v0.1.0) - 2026-12-24

### Added

- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(app-sdk)* add view-tree and input v1 contracts
- *(latticed)* add the worker daemon binary
- *(relay)* add the lattice-relay binary
- *(workspace)* add the sans-io worker workspace owner core
- *(log)* add local structured json-lines logging crate
- *(deck)* run the demo through the worker app runtime
- *(hosts)* add the worker app runtime over provisioning and reconcile
- *(apps)* add the test-only sample pane package
- *(hosts)* add the pkg inventory and transfer service crate
- *(apps)* build the demo app as a canonical package
- *(app-sdk)* add the package build step for authored toml manifests
- *(hosts)* add the worker package cache crate
- *(app-sdk)* add the package contract crate
- *(apps)* add demo app package with committed components

### Fixed

- *(apps)* exclude unified async-spawn futures from 1.0 source_hash
- *(files)* fix rustdoc links and 1.0 source_hash
- *(log)* check every owned file and harden write failures

### Other

- *(scripts)* regenerate packages through cargo gc
- *(relay)* rename relay protocol crate to lattice-relay-proto
- *(apps)* drop the provisional demo package id
- *(apps)* document dependency renaming in the guest sdk readme
- *(apps)* hash build config and locked guest deps in source_hash
- *(apps)* check the demo guests' whole dependency closure for demo-9
- *(apps)* port the demo guests to lattice-app-guest
- *(apps)* detect stale demo components offline
