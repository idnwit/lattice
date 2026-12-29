# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-app-service-v0.1.0) - 2026-12-29

### Added

- *(latticed)* serve intent channels without dropping inputs
- *(latticed)* reconnect to latticed-proc with backoff
- *(worker)* wire latticed-proc daemon and process host
- *(app-service)* serve instance.create and instance.close
- *(apps)* add worker app service binding intents and sync channels

### Fixed

- *(latticed)* drop oversized intent frames unsubmitted
- *(app-runtime)* retry instance recovery timers and closes
- *(app-runtime)* make instance recovery transactional
- *(app-service)* settle instance calls before routing errors propagate

### Other

- *(hosts)* wait for the broker thread in the intent stream tests
- *(latticed)* fill the FIFO so stream intents really wait
- *(specs)* reconcile R6 specs and stale crate docs
- *(apps)* drop the provisional demo package id
