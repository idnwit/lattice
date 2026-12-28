# Effects
Status: draft
Owns: the viewer-facing transient-effects contract on the viewing deck, including the 1.1.0 host-call envelope.
Abstract: effects are fire-and-forget actions a viewer invokes on the deck it runs on. Effects are not state, so they never appear in the view tree and never synchronize, and one contract owns every method so future effects add rows rather than contracts. Built-in trusted viewers at `api` `1.1.0` through `1.3.0` receive the effects interface, and `1.4.0` adds explicit manifest capability declarations; ungranted imports fail instantiation.

```mermaid
flowchart LR
    viewer["viewer handle()"] -- "effect(method, payload)" --> host["deck host"]
    host --> effect["local effect on this deck"]
```

- EF-1: Effects are local to the deck where the viewer runs.
- EF-2: Effects never travel to the worker as platform behavior.
- EF-3: Every effect invocation is fire and forget and produces no worker-visible state.
- EF-4: One uniform invoke mechanism carries all methods, so a new effect adds a method row, not a contract.
- EF-5: Apps must not use shared worker state as an effect side channel per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).

## Methods
| Method | Effect on this deck | Payload record |
|---|---|---|
| `write_clipboard` | Replace the clipboard contents with plain text | canonical postcard `string` |
| `notify` | Show one system notification | canonical postcard `{ title: string, body: string }` |
| `open` | Open a URI or project-relative path with the system handler | canonical postcard `string` |

- EF-6: All arguments are plain text strings.
- EF-7: The deck host owns consent prompts, rate limits, and presentation for every method.
- EF-25: A granted 1.1.0 viewer imports `effects-host.effect(method: string, payload: list<u8>) -> result<_, string>`, accepts only the methods and payloads above, returns `ok` for an accepted invocation, and returns an error string without effect for an unknown method or malformed payload.
- EF-26: Effect payload bytes encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md) and are at most `MAX_EFFECT_PAYLOAD_BYTES`; an over-bound payload returns an error with no effect.
- EF-27: The deck grants the effects interface only to built-in trusted packages at `api` `1.1.0` through `1.3.0`, and requires explicit `1.4.0` manifest capability declarations starting in `1.4.0` per WR-68 of [15-wasm-runtime.md](15-wasm-runtime.md); ungranted or `1.0.0` imports fail instantiation per WR-19 and WA-22.
- EF-28: The host dispatches accepted effect calls in call order without returning OS outcomes, and a viewer calls effects only from `handle` and `query-result`; `render` invokes no effect per WR-62.
- EF-29: The deck paste chord reads the deck clipboard and sends a terminal paste intent.

## Clipboard
- EF-8: Clipboard contents never go to the worker as platform behavior.
- EF-9: No clipboard read effect exists in R9; deck paste reads the clipboard through the product chord, not an app effect.
- EF-10: Continuous read access would expose every copied item, so any future read is one-shot and explicit.
- EF-11: Apps must not copy machine credentials or service tokens to the clipboard beyond explicit user intent.
- EF-30: The deck host drops a `write_clipboard` call from an instance whose placement is not focused.
- EF-31: A placement is focused only while the active deck window shows it as its focused pane.
- EF-34: Each deck window has its own focused pane, and the pane of a window that is not active is not focused.
- EF-32: A viewer with no placement, such as a tool panel, cannot write the clipboard.
- EF-33: A dropped write changes nothing and is not retried when focus returns.

The window condition keeps a program from replacing the clipboard while the user works in another application.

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

| Constant | Meaning | Value |
|---|---|---|
| `MAX_EFFECT_PAYLOAD_BYTES` | largest effect payload byte sequence | code const |

## Open questions
- TBD: what maximum lengths and per-app rate limits apply to text, title, and body?
- TBD: what exact user interaction would authorize a future one-shot clipboard read?
- TBD: can a notification carry an action, deep link, or replacement, and can an app withdraw one?
- TBD: which URI schemes may `open` accept, and how are dangerous schemes refused?
- TBD: how does a project-relative path resolve when the project root is not mounted on the viewing deck?
- TBD: how does a runner event reach decks that do not view the instance?
- TBD: what exact `1.4.0` capability resource syntax declares `effects-host` methods (`write_clipboard`, `notify`, `open`)?
