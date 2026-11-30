# BRICKIE.md — Architecture as a zoomable map

A design philosophy for structuring a codebase with [brickie](https://github.com/idnwit/brickie) composites. It applies to any Rust workspace. It builds on OOP, KISS and DRY. Repo-specific rules stay in `.rules/architecture.md`.

## The idea

Read the architecture like a map:

- Zoomed out, you see a few large regions and the roads between them.
- Zoom into one region and it opens into its districts. Its neighbours stay closed.
- Each zoom level shows one kind of thing at one level of abstraction. Never a country next to a street.

In brickie terms, a level is one `brickie.toml`. A region is a composite brick whose children live in its own `brickie.toml`. A road is a `[[link]]` with a reason.

## Rules

### Levels

1. **One level, one abstraction.** Typical levels:
   - L0: subsystems.
   - L1: crates.
   - L2: modules inside a large crate.

   Never put a crate beside a subsystem, or a module beside a crate.
2. **3 to 9 boxes per level.**
   - More than 9: group them into composites.
   - Fewer than 3: flatten the level into its parent.
   - Exception: a composite that marks a trust boundary may have 2 children. Its `exports` and the missing roads into it are the boundary.
3. **Zoom only where there is detail worth hiding.** Depth follows size, not symmetry. Most trees need 2 levels and rarely 3.
4. **Every box has a one-line description in its level's vocabulary.**
   - An L0 description names a capability: "dials and keeps peer connections".
   - An L2 description names a mechanism: "sans-IO registration rounds".
   - A description never repeats its parent's.

### OOP: a composite is an object

5. **Encapsulation.** A composite's children are private. Its `exports` are its public interface. Code outside reaches only exported children; brickie reports anything else as `deps/private`.
6. **Abstraction.** The parent box says *what*. Its children say *how*. If a reader needs the children to understand the parent, the parent's description is wrong.
7. **Single responsibility.** A box has one reason to change. A description that needs "and" to list unrelated jobs is two boxes.
8. **Dependency inversion.** Upper boxes depend on contracts (traits, wire types) in lower boxes, never on concrete adapters. The composition root, a binary, picks the concrete adapter and passes it in.
9. **Interface segregation.** Export the smallest set of children that callers need. Each export is a promise.

### KISS

10. **Edges point down; no cycles at any level.**
11. **Check an edge at the lowest common ancestor.** An edge from `deck/core` to `net/transport` is the L0 road `deck -> net`. Siblings never see each other's insides.
12. **Few rules per level (about 8 or fewer), links as their instances.**
    - A `[[rule]]` states a principle a human owns, for example "binaries pick the concrete I/O".
    - A `[[link]]` is one allowed road with its reason.
    - A link no rule allows is a design question, not a fix.
13. **Fewer boxes, fewer roads.** Every box and every link must earn its place. Prefer deleting a box to adding a rule.
14. **Row order inside a composite.** When a composite has internal layers, express them as that composite's rules or `[[group]]`s. Members of one group never depend on each other. Do not push internal layering up to the root.

### DRY

15. **A fact lives at one level.**
    - A road between two subsystems is declared once, at their common ancestor, not once per crate pair.
    - A layer order is declared once, in the composite it orders.
16. **Shared code has one home.** A box shared by two or more real users sits at the lowest level both can reach. A shared box with one user is a smell; inline it.
17. **One source of truth per view.** `brickie.toml` owns the graph. Prose docs link to it and explain the *why*. They never copy the edge list.

## Smells

| Smell | Fix |
|---|---|
| A flat root with every crate as a sibling, layered only by tags | Nest the crates into 3–9 subsystem composites |
| A composite with one child | Flatten it |
| A level with more than 9 boxes | Group by responsibility |
| An edge into a sibling's child | Export the child, or move the code |
| A description that names a sibling's internals | Rewrite it at its own level |
| Same-layer siblings that depend on each other | Split the layer, or merge the boxes |
| A test-only edge that goes up a level | Move the test to the upper box, or a `--scope test` link with its reason |
| A stale description after a refactor | Update it in the same PR |

## Working with brickie

- **Look first.** Run `brickie design show` (or `--in <composite>`) before every edit. Never reuse a remembered base.
- **Draft, check, approve, publish.** A topology change needs a design draft and the owner's approval before code.
- **Nesting.**
  - `brickie design brick nest NAME CHILD...` makes a composite from siblings.
  - `unnest` reverses it.
  - `brick add --kind composite` starts an empty one.
- **Interface.** `brickie interface <brick>` shows what a box exposes. Read it before you use a box from outside.
- **Gate.** `brickie check --measure --format short` exits 0. A stale cache counts as a failure.

## Review checklist

- [ ] Each level holds only one kind of box, with 3–9 boxes.
- [ ] Each description is one line, at its level, and current.
- [ ] Every cross-composite edge goes through `exports`.
- [ ] Every link has a reason, and some rule allows it.
- [ ] No upward edge and no cycle; test-only exceptions are scoped and justified.
- [ ] No shared box with a single user.
