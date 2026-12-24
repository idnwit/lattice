# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-proc-host-v0.1.0) - 2026-12-24

### Added

- *(apps)* answer terminal queries and add kitty keyboard flags
- *(latticed)* reconnect to latticed-proc with backoff
- *(worker)* wire latticed-proc daemon and process host

### Fixed

- *(proc)* leave input queue room for typed input
