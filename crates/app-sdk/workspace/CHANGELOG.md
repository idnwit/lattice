# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-workspace-v0.1.0) - 2026-12-24

### Added

- *(latticed)* force kill a tab with workspace.tab.kill
- *(workspace)* implement rename, close, kill, and remove RPCs
- *(app-runtime)* create projects beneath the worker roots
- *(workspace)* add the /projects schema and project.create payloads
- *(workspace)* bind sessions to projects per wspc-41
- *(workspace)* encode the instance rpc payloads per ir-2, ir-7, ir-10
- *(app-sdk)* add ui platform contract crates

### Other

- *(specs)* reconcile R6 specs and stale crate docs
- *(latticed)* cover store and root startup failures
