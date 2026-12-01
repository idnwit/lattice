# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.1](https://github.com/idnwit/lattice/releases/tag/latticed-proc-v1.0.1) - 2026-12-01

### Added

- *(release)* give each binary its own version, released by release-plz
- *(proc)* give latticed-proc its own version, starting at 1.0.0
- *(proc)* make the journal budget a hard byte cap of its region
- *(proc)* keep latticed-proc state in regions and upgrade in place

### Fixed

- *(proc)* survive a failed execve, read without searching, check fds

### Other

- round the proc crate line budgets up to 500-line steps
- enforce per-crate line budgets with check-budgets.sh
- *(proc)* split framing into lattice-proc-wire under hosts/proc
- *(proc)* write upgrade test executables through a child sh
- binaries as L0 leaves, one README per brick
