# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-wasm-runtime-v0.1.0) - 2026-12-24

### Added

- *(transport)* add the intent channel id and its frames
- *(apps)* sample disk usage in the stats app
- *(app-sdk)* add api 1.4.0 timer capability and guest time
- *(app-sdk)* add 1.3 async capabilities and futures guest sdk
- *(app-sdk)* add WIT 1.2 fs-read runtime and capabilities
- *(deck)* wire 1.1 viewers and terminal package
- *(app-sdk)* add WIT 1.1 capability plumbing and manifest fields
- *(app-sdk)* expose app id grammar and wit version parts
- *(app-sdk)* parse app intent wire methods
- *(app-sdk)* add wasm runtime contract crate

### Fixed

- *(proc)* leave input queue room for typed input
- *(wasm-runtime)* require IPv6 literals for bracketed net hosts
- *(app-sdk)* canonicalize async targets and split capability modules
