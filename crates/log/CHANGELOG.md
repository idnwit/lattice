# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-log-v0.1.0) - 2026-12-24

### Added

- *(deck)* write local structured logs
- *(relay)* add the lattice-relay binary
- *(log)* add local structured json-lines logging crate

### Fixed

- *(log)* bound the wait for the writer on stop
- *(log)* check every owned file and harden write failures
