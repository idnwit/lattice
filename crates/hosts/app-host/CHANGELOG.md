# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-app-host-v0.1.0) - 2026-12-24

### Added

- *(latticed)* force kill a tab with workspace.tab.kill
- *(host)* wire api 1.4.0 timer host and periodic tick driver
- *(latticed)* reconnect to latticed-proc with backoff
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(worker)* wire latticed-proc daemon and process host
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(app-runtime)* recover pane instances across restart
- *(app-host)* serve platform streams beside /instances
- *(deck)* run the demo through the worker app runtime
- *(app-host)* take the wire project string so ir-20 checks app first
- *(app-host)* split an explicit pane close around its answer per ir-16
- *(app-host)* reconcile scoped instances through a sans-io planner
- *(hosts)* add app-host runner and worker instance state machine

### Fixed

- *(app-host)* commit failed reconnect state before daemon loss
- *(app-sdk)* harden fs-read confinement and 1.2 routing
- *(app-runtime)* correct close retry cancellation and backoff
- *(app-runtime)* retry instance recovery timers and closes
- *(app-runtime)* make instance recovery transactional
- *(app-runtime)* draw a fresh /instances incarnation per runtime
- *(app-host)* commit closing before marking the slot per ir-16
- *(app-host)* report failed creates and keep replaced records backed
- *(hosts)* fail start as host failure after tip-0 registration

### Other

- *(scripts)* regenerate packages through cargo gc
- *(specs)* reconcile R6 specs and stale crate docs
- *(apps)* drop the provisional demo package id
- *(apps)* add crash runner fixture and isolation tests
- *(hosts)* fix app-host readme intra-doc link
