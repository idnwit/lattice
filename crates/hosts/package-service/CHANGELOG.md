# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-package-service-v0.1.0) - 2026-12-19

### Added

- *(hosts)* add the worker app runtime over provisioning and reconcile
- *(hosts)* add the pkg inventory and transfer service crate

### Fixed

- *(app-runtime)* make instance recovery transactional
- *(deck)* bound the deck cache, compile off the owner, serve pkg.get
- *(hosts)* stop linking a private item from fetch_verified docs
- *(hosts)* keep package fetches moving past silent or dropped calls
