# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-workspace-owner-v0.1.0) - 2026-12-24

### Added

- *(latticed)* force kill a tab with workspace.tab.kill
- *(workspace)* implement rename, close, kill, and remove RPCs
- *(worker)* wire latticed-proc daemon and process host
- *(workspace-owner)* load durable trees and never reuse their ids
- *(workspace)* add the sans-io worker workspace owner core

### Fixed

- *(app-runtime)* retry instance recovery timers and closes
- *(app-runtime)* make workspace detach the only im-12 trigger
