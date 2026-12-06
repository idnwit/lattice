# Notify

Status: draft
Owns: the viewer-facing system-notification contract on the viewing deck.

Abstract: a viewer posts a system notification on the device where it runs. Notifications are device-local effects, never synchronized worker state. Runner-initiated notification of non-viewing decks is unresolved.

```mermaid
flowchart LR
    viewer["viewer"] -- "post(title, body)" --> nc["this deck's notification center"]
```

- NT-1: Notifications are device-local effects, not synchronized state per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- NT-2: A viewer can notify only while it runs on a deck.
- NT-3: The platform owns delivery, system consent, rate limits, and presentation.
- NT-4: v1 serves built-in trusted apps only, so no Lattice permission machinery exists.
- NT-5: TBD: what mechanism carries the post call from viewer WASM to the deck host?

## Methods

| Method | Effect on this deck |
|---|---|
| `post(title, body)` | Show one system notification |

- NT-6: Calls are fire and forget and produce no worker-visible state.
- NT-7: Title and body are plain text strings.
- NT-8: Apps must not include secrets or hidden tracking identifiers.
- NT-9: TBD: what are maximum title and body lengths and the per-app rate limit?
- NT-10: TBD: can a notification carry an action, deep link, tag, or replacement, and can an app withdraw one?

## System interaction

| System condition | Result |
|---|---|
| Consent granted | Notification may appear |
| Consent denied | Nothing appears |
| Focus or do-not-disturb mode | System controls presentation |
| Deck backgrounded | Platform-dependent |

- NT-11: The operating system may impose user consent, and Lattice never overrides system denial.
- NT-12: `post` does not guarantee visual display, so apps must never rely on delivery for correctness.
- NT-13: Critical shared state must remain visible in committed app state.
- NT-14: TBD: can the app observe whether system consent was denied?

## Delivery boundary

```mermaid
flowchart LR
    vevent["viewing deck: viewer event"] --> post["post"] --> notif["notification on same deck"]
    revent["non-viewing deck: runner event"] --> tbd["TBD"] --> maybe["notification?"]
```

- NT-15: A viewer exists only on decks currently viewing the instance, so `post` cannot reach other decks.
- NT-16: Agent approval and completion need a broader product mechanism, owned outside this spec.
- NT-17: TBD: how does a runner event notify decks that do not view the instance?

## Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Long-running task completion | Secrets or credentials |
| Agent waiting for input when visible | High-frequency progress spam |
| Locally relevant device event | Shared chat or durable activity feed |

## Invariants

- NT-18: System denial shows nothing.
- NT-19: Notification content is never synchronized to the worker as a platform effect.
- NT-20: Notification delivery is never required for correctness.

## Open questions

- TBD: how does notification activation focus the originating instance?
- TBD: are notifications persistent, time-sensitive, or critical on mobile?
- TBD: what is the cross-deck notification architecture for runner events?
