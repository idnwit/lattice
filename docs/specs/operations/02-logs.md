# Logs

Status: draft
Owns: the boundary between node logs and operations specs.
Composes `../core/06-system-model.md`; it must not redefine its semantics.

Abstract: [../core/06-system-model.md](../core/06-system-model.md) owns the overview contract: every node component writes structured logs that persist locally and stay retrievable.
This operations spec defines no extra runtime behavior.

Log sources, file location, line format, rotation, and redaction are implementation concerns, not spec contracts.
Operational interaction — viewing, filtering, retrieval — has no spec yet.

## Open questions

TBD: Will future node roles require additional log sources?
TBD: Where does operational log viewing live: a CLI spec, a deck UI spec, or both?
