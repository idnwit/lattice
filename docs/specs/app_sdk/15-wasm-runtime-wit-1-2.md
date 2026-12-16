# WASM runtime WIT 1.2.0 additions

Status: draft
Owns: the additive `lattice:app@1.2.0` runner `fs-host` interface, its exact WIT declarations, and the 1.2.0 ABI value bounds.

Abstract: this child of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md) defines the additive 1.2.0 WIT declarations over 1.1.0. The 1.0.0 and 1.1.0 snapshots stay byte-for-byte unchanged, and the viewer world gains no import or export. Entry and etag semantics start in [04-fs.md](04-fs.md).

## WIT additions 1.2.0
- WA-25: The `lattice:app@1.2.0` package is the 1.1.0 WIT text with the package version changed to `1.2.0`, the exact declarations below added inside `interface types`, the new `fs-host` interface, and `import fs-host;` added inside world `runner`.
```wit
// added inside the existing interface types:
enum entry-kind { file, dir, symlink }
record entry {
    name: string,
    kind: entry-kind,
    size: u64,
    mtime: s64,
    etag: option<string>
}
record dir-listing {
    entries: list<entry>,
    truncated: bool
}
enum fs-error { not-found, denied, too-large, io }
interface fs-host {
    use types.{entry, dir-listing, fs-error};
    read-dir: func(path: string) -> result<dir-listing, fs-error>;
    stat: func(path: string) -> result<entry, fs-error>;
    read-text: func(path: string) -> result<string, fs-error>;
}
// added inside world runner:
import fs-host;
```
- WA-26: The 1.2.0 additions are additive over 1.1.0; world `viewer` is unchanged and both worlds keep the same required exports.
- WA-27: `fs-host` is runner-only; a viewer importing it fails instantiation per WR-19 and WA-2.
- WA-28: WIT order of `entry-kind` is `file`, `dir`, `symlink`, and `fs-error` is `not-found`, `denied`, `too-large`, `io`.
- WA-29: `entry` field order is `name`, `kind`, `size`, `mtime`, `etag`; `etag` is `some` exactly for `kind = file`, and `entries` is sorted ascending byte-wise by `name` with unique names.
- WA-30: `read-dir` returns at most `DIR_LISTING_MAX_ENTRIES` entries with `truncated` true when more exist, and `read-text` returns UTF-8 text of at most `TEXT_READ_MAX_BYTES` bytes per [04-fs.md](04-fs.md).
- WA-31: Every `fs-host` path is a `RelPath` of [04-fs.md](04-fs.md) encoded as a WIT string; invalid paths return `denied`.
- WA-32: The 1.2.0 bounds are `RELPATH_MAX_BYTES`, `DIR_LISTING_MAX_ENTRIES`, `TEXT_READ_MAX_BYTES`, and `MAX_ETAG_BYTES` of [04-fs.md](04-fs.md).
