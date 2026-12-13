# Screenshots

This directory collects user-visible proof screenshots for the PoC.

## Rules

1. Add screenshots only from a real running harness, never mockups.
2. Name files by milestone, date, and state, such as `r6-2026-01-deck-connected.png`.
3. Capture normal, loading, offline, failed, and degraded states when they exist.
4. Keep design mockups in `docs/images/`; this directory is implementation evidence.
5. The directory stays empty except for this README until the deck harness can render real UI.
6. The target harness is the GPUI deck ([../architecture/decisions.md](../architecture/decisions.md), D67), which replaces the temporary NSH `bins/deck` harness.
