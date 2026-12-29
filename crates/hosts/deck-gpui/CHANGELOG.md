# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/idnwit/lattice/releases/tag/lattice-deck-gpui-v0.1.0) - 2026-12-29

### Added

- *(deck)* session-derived focus composition and tools-panel toggle ([#196](https://github.com/idnwit/lattice/pull/196))
- *(deck)* open a session or a tab in its own window ([#195](https://github.com/idnwit/lattice/pull/195))
- *(pair)* [**breaking**] pair live by invite over a stateless relay
- *(deck)* draw terminal selection, overlays, and pointer drags
- *(view-tree)* add the TerminalView widget
- *(deck)* take text from platform input methods
- *(deck)* force kill a tab from its menu and chord
- *(deck)* add editable shortcuts and the Keyboard page
- *(deck)* draw box and block characters as cell geometry
- *(deck)* show working chords and disable unbuilt controls
- *(deck)* show worker CPU, RAM and disk in a compact widget
- *(deck-gpui)* render native TreeRow and redesign tools panel
- *(view-tree)* add TreeRow widget for native file tree rendering
- *(deck-gpui)* enable context menu rename and destructive actions
- *(stats)* add dev.lattice.stats app and wire worker card meters
- *(deck)* configurable chord fallbacks and kill confirm
- *(deck-gpui)* implement 52px collapsed rail and tabless settings
- *(deck-gpui)* match modular design system and simulator parity
- *(deck-gpui)* add worker card, settings, context menu, and UX fixes
- *(deck)* bundle OpenMono fonts and remove legacy tree
- *(deck)* render terminal view and route input
- *(app-sdk)* add view-tree and input v1 contracts
- *(deck)* open apps from the picker into sessions
- *(deck)* create and select sessions in the tree
- *(deck)* add project tree and create-project dialog
- *(deck)* render and wire the add-worker surface
- *(workspace)* bind sessions to projects per wspc-41
- *(deck)* replace the nsh harness with the gpui deck binary
- *(deck)* return the next frame from the gpui input sink
- *(deck)* render the unavailable pane state in the gpui adapter
- *(deck)* add the gpui deck adapter over deck-model frames

### Fixed

- *(deck)* make terminal scrolling smooth and configurable ([#194](https://github.com/idnwit/lattice/pull/194))
- *(deck)* keep the screen updating during a burst of keys
- *(deck)* release an ended drag to its own node and worker
- *(deck)* report a clipboard write without reading it back
- *(deck)* read a composed chord's key from its character
- *(deck)* force kill the tab whose context menu is open
- *(deck)* end a shortcut edit on every pointer release
- *(deck)* correct shortcut recording and reserved chords
- *(deck-gpui)* polish file tree, focus restore, and context menu
- *(app-host)* commit failed reconnect state before daemon loss
- *(deck-gpui)* align deck UI with design system
- *(deck)* skip disabled submit in create-project tab cycle
- *(deck)* scope gpui drafts by placement and mark interim copy
- *(deck)* keep input drafts while a field is disabled

### Other

- *(deck)* split the terminal grid out of its renderer
- *(r6)* close out the first complete PoC milestone
- *(specs)* pin canonical manifest, cache bounds, and create project
