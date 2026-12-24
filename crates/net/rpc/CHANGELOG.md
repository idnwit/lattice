# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-rpc-v0.1.0) - 2026-12-24

### Added

- *(transport)* add the intent channel id and its frames
- *(rpc)* add raw-byte one-shot calls for opaque payload methods
- *(rpc)* add dot-boundary method prefix routing
- *(net)* [**breaking**] add transport rpc pairing harness

### Fixed

- *(transport)* keep accepting after a bad stream
- *(rpc)* poison a frame reader after a failed read
- *(rpc)* keep a half-read frame across dropped channel reads

### Other

- *(rpc)* drive rpc tests over lattice-reliable-memory
