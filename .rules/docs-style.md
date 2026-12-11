# Docs style

Docs are short, complete, and scannable. Write for an engineer who will implement from them.

## Rules

1. **English only.**
2. **Lead with the rule, then the reason.** One line each when possible.
3. **Plain grammar.** Full sentences, but no filler. Unlike chat, keep articles: docs persist.
4. **Max 20 words per sentence.** Active voice. Present tense. "Worker sends X", not "X will be sent".
5. **One term per concept.** Use the glossary in `docs/specs/core/06-system-model.md`. Add new terms there first.
6. **Tables for enumerations** (tokens, states, keys, fields). Prose for behavior and reasons.
7. **Exact values.** Hex, px, ms, ports, key chords. Never "about" or "small".
8. **Mark unknowns.** `TBD: <question>` inline. Never invent a value to fill a gap.
9. **No duplication.** Link to the owning doc instead of copying. Tokens live only in `tokens.json` and `tokens.md`.
10. **Small files.** One topic per file. Split past ~200 lines. Spec files use the stricter ≤120-line budget of `.rules/spec-organization.md` rule 2.
11. **Repo-relative links.** Never absolute filesystem paths.
12. **No decoration.** No emoji, no marketing tone, no "simply" or "just".
13. **Every spec is one flat document.** An abstract, then sections by topic — no Design/Details split.
14. **The whole spec fits two printed A4 pages.** It explains the design idea, not the implementation detail.
15. **Specs use little prose.** Prefer diagrams, tables, bullets, and short numbered rules.
16. **A spec never becomes a wall of text.** One line carries one idea.
17. **Details also optimize reviewability.** Use Mermaid diagrams, flow tables, state tables, and constants.
18. **Details avoid dense prose.** Turn long explanation into steps, tables, or diagrams.
19. **Max 3 sentences per prose paragraph.** A fourth sentence means the paragraph becomes steps, a table, or a diagram.
20. **One numbered rule is one sentence and one claim.** Two claims in one line split into two rules. Conditions go in tables or sub-bullets, not in clauses.
21. **Diagrams are mandatory past a threshold.** A flow with more than 2 parties gets a sequence diagram. A state machine with 3 or more states gets a state table or state diagram. A layer or ownership claim gets a box diagram.
21a. **Structural diagrams use Mermaid.** Flows, sequences, state machines, layer boxes, and trees are ```mermaid blocks, never ASCII art. Screen wireframes stay ASCII — mermaid cannot express them.

## Spec file template

```md
# NN — Title

Status: draft | stable
Owns: <what this spec is the source of truth for>

Abstract: <at most 5 sentences — what it is, what it owns, what it composes>

## <topic section>
Diagrams, tables, bullets, and short numbered rules.

## <topic section>
…

## Open questions
- TBD: …
```

## Pre-commit check

- Every value traceable to the canvas, simulator, or a decision note?
- Every `TBD` phrased as a question?
- Glossary terms used consistently?
- Links resolve?
- No prose paragraph over 3 sentences? Count only lines outside tables, bullets, and code blocks.
- Every numbered rule a single sentence with a single claim?
- Every multi-party flow drawn as a sequence diagram? Every state machine drawn as a state table or diagram?
- `scripts/check-docs-density.sh` passes? It enforces rules 19 and 20 mechanically.
