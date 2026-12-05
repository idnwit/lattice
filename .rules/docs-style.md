# Docs style

Docs are short, complete, and scannable. Write for an engineer who will implement from them.

## Rules

1. **English only.**
2. **Lead with the rule, then the reason.** One line each when possible.
3. **Plain grammar.** Full sentences, but no filler. Unlike chat, keep articles: docs persist.
4. **Max 20 words per sentence.** Active voice. Present tense. "Worker sends X", not "X will be sent".
5. **One term per concept.** Use the glossary in `docs/specs/core/00-system-model.md`. Add new terms there first.
6. **Tables for enumerations** (tokens, states, keys, fields). Prose for behavior and reasons.
7. **Exact values.** Hex, px, ms, ports, key chords. Never "about" or "small".
8. **Mark unknowns.** `TBD: <question>` inline. Never invent a value to fill a gap.
9. **No duplication.** Link to the owning doc instead of copying. Tokens live only in `tokens.json` and `tokens.md`.
10. **Small files.** One topic per file. Split past ~200 lines.
11. **Repo-relative links.** Never absolute filesystem paths.
12. **No decoration.** No emoji, no marketing tone, no "simply" or "just".
13. **Every spec has two parts.** `## Design` gives the abstraction contract. `## Details` completes it.
14. **Design fits one printed A4 page.** It explains the design idea, not the implementation detail.
15. **Design uses little prose.** Prefer diagrams, tables, bullets, and short numbered rules.
16. **Design never becomes a wall of text.** One line carries one idea.
17. **Details also optimize reviewability.** Use SVG, Mermaid, ASCII diagrams, flow tables, state tables, and constants.
18. **Details avoid dense prose.** Turn long explanation into steps, tables, or diagrams.

## Spec file template

```md
# NN — Title

Status: draft | stable
Owns: <what this spec is the source of truth for>

## Design
One A4 abstraction page. Diagrams, tables, bullets, and short rules.

## Details
Visual expansion: flows, ASCII/SVG/Mermaid diagrams, tables, constants, and edge cases.

### Open questions
- TBD: …
```

## Pre-commit check

- Every value traceable to the canvas, simulator, or a decision note?
- Every `TBD` phrased as a question?
- Glossary terms used consistently?
- Links resolve?
