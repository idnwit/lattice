# File system roots

Status: draft
Owns: the worker root set that confines project folders under FS-10 of [04-fs.md](04-fs.md).

Abstract: this child of [04-fs.md](04-fs.md) defines which directories of one worker may hold project folders. The root set is the worker user's home directory plus configured extra entries, all in canonical form. Project creation validates its folder against this set per PJ-31 of [14-project.md](14-project.md).

## Root set

| Root | Source |
|---|---|
| home | the worker user's home directory, always present |
| additional | entries of `[worker] project_roots` per PAIR-43 to PAIR-46 of [../core/07-pairing-config.md](../core/07-pairing-config.md) |

- FSR-1: The worker roots are exactly the home directory and the configured additional entries of the table above.
- FSR-7: Home resolution uses the operating-system user home of the worker process, and an absent or non-canonicalizable home stops the worker like FSR-3.
- FSR-2: Every root is canonicalized in the FS-8 way of [04-fs.md](04-fs.md) before any containment check.
- FSR-3: A configured entry that does not canonicalize to an existing directory stops the worker at start, and the worker never silently drops it.
- FSR-4: A project folder lies within the roots when its canonical form equals a canonical root or a path beneath one.
- FSR-5: The denials of FS-28 and FS-29 of [04-fs.md](04-fs.md) apply within every root, including the home directory.
- FSR-6: The containment check runs at project creation, at worker start for every existing project folder, and when the root is opened, per FS-10 of [04-fs.md](04-fs.md).
- FSR-8: Every `fs-read` or project-level 1.3.0 `fs` call rechecks the resolved project root, escaping symlinks, and denied objects against this root set per FS-11 and FS-28.

## Open questions

- TBD: what does the startup recheck of FSR-6 do to a project whose folder no longer lies within the roots?
