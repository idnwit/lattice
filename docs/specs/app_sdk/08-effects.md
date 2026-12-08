# Effects

Status: draft
Owns: the viewer-facing transient-effects contract on the viewing deck.

Abstract: effects are fire-and-forget actions a viewer invokes on the deck it runs on. Effects are not state, so they never appear in the view tree and never synchronize, and one contract owns every method so future effects add rows rather than contracts. v1 serves built-in trusted apps only, so no permission machinery exists.

```mermaid
flowchart LR
    viewer["viewer"] -- "invoke(method, args)" --> host["deck host"] --> effect["local effect on this deck"]
```

- EF-1: Effects are local to the deck where the viewer runs.
- EF-2: Effects never travel to the worker as platform behavior.
- EF-3: Every effect invocation is fire and forget and produces no worker-visible state.
- EF-4: One uniform invoke mechanism carries all methods, so a new effect adds a method row, not a contract.
- EF-5: Apps must not use shared worker state as an effect side channel per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).

## Methods

| Method | Effect on this deck |
|---|---|
| `write_clipboard(text)` | Replace the clipboard contents with plain text |
| `notify(title, body)` | Show one system notification |
| `open(target)` | Open a URI or project-relative path with the system handler |

- EF-6: All arguments are plain text strings.
- EF-7: The deck host owns consent prompts, rate limits, and presentation for every method.

## Clipboard

- EF-8: Clipboard contents never go to the worker as platform behavior.
- EF-9: No clipboard read method exists in v1.
- EF-10: Continuous read access would expose every copied item, so any future read is one-shot and explicit.
- EF-11: Apps must not copy machine credentials or service tokens to the clipboard beyond explicit user intent.

## Notifications

- EF-12: Notifications are device-local effects, not synchronized state.
- EF-13: Apps must not include secrets or hidden tracking identifiers in notifications.
- EF-14: `notify` does not guarantee display, since the operating system owns consent and presentation, so apps must never rely on delivery for correctness.
- EF-15: Lattice never overrides system denial of notification consent.

## Open

- EF-16: The target of `open` is either a URI or a path relative to the invoking instance's bound project.
- EF-17: The deck host owns handler selection for the target.
- EF-18: The effect is fire and forget, and the app receives no credentials or host details in return.
- EF-19: Lattice IDE integration is built by composing ports forwarding with the `open` effect, not by a dedicated contract.
- EF-20: The host may present a confirmation for project-relative paths whose resolution is ambiguous.
- EF-24: An instance without a project binding may open URI targets only; project-relative targets are invalid.

## Data-flow boundary

| Data flow | Allowed |
|---|---|
| Viewer-provided effect payload → this deck | Yes |
| Effect payload → worker | Never as platform behavior |
| Effect payload → synchronized app state | Never without explicit user action |
| Clipboard contents → viewer | Only under an unresolved future read contract |

## Invariants

- EF-21: An effect affects only the deck where the invoking viewer runs.
- EF-22: No effect content reaches the worker as platform behavior.
- EF-23: Apps cannot use effects to bypass worker confirmation for shared state.

## Open questions

- TBD: what mechanism carries effect invocations from viewer WASM to the deck host, shared with other viewer-side calls?
- TBD: what maximum lengths and per-app rate limits apply to text, title, and body?
- TBD: what exact user interaction would authorize a one-shot clipboard read?
- TBD: can a notification carry an action, deep link, or replacement, and can an app withdraw one?
- TBD: which URI schemes may `open` accept, and how are dangerous schemes refused?
- TBD: how does a project-relative path resolve when the project root is not mounted on the viewing deck?
- TBD: how does a runner event reach decks that do not view the instance?
