# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-terminal-emulator-v0.1.0) - 2026-12-24

### Added

- *(apps)* select by multi press and settle the copy rules
- *(apps)* track wrapped rows and OSC 52 writes in the emulator
- *(apps)* answer terminal queries and add kitty keyboard flags
- *(terminal)* add terminal emulator core

### Fixed

- *(apps)* keep repainted lines joined and report lost copies at once
- *(apps)* keep copied text correct and never lose a copy silently
