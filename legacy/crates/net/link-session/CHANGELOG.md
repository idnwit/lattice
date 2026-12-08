# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-link-session-v0.1.0) - 2026-12-04

### Fixed

- *(link)* no doc links to private constants
- *(link)* serve the proven share from a paced round-robin queue
- *(link)* one UNKNOWN_INDEX per source per window, proven INIT or not

### Other

- *(link)* a newcomer waits at most one round of the queue
- *(link)* keep per-source counts for one window only
- *(link)* count the trusted share in Work, not a budget view
- *(link)* private fields on sessions, hellos, origins and calls
- *(link)* split the session crypto into lattice-link-session
