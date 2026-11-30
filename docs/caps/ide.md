# Capability: ide

Status: draft
Owns: opening a project path in a desktop IDE, as seen by apps.
Id: `dev.lattice.deck.ide`, version 1. Sides: viewer (deck only). Internals: [17-ssh-ingress.md](../architecture/17-ssh-ingress.md). User-visible behavior: [specs/08-ide-access.md](../specs/08-ide-access.md). Decision: D60.

## Methods

| Method | Effect on this deck |
|---|---|
| `open(path: RelPath)` | Open `path` of the principal's project in an IDE on this deck |

1. The host owns the SSH grant prompt, the IDE choice, and the URI (specs/08-ide-access.md, rule 11).
2. On mobile, the host offers the handoff to a desktop deck (specs/08-ide-access.md, rule 13).

## Needs

None.

## Permission

```toml
[caps."dev.lattice.deck.ide"]
version = 1
```

## Invariants

1. `open` never grants SSH without the user's answer to the grant prompt. Check: test `ide_open_without_grant_prompts_first`.
