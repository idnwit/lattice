# Notify

Status: draft
Owns: the viewer-facing system-notification capability on the viewing deck.
Capability id: `dev.lattice.deck.notify`, version 1. Side: viewer.

## Design

Notify posts a system notification on the device where the viewer runs.

```text
viewer ── post(title, body) ─▶ this deck notification center
```

1. Notifications are device-local effects.
2. They are not synchronized worker state.
3. A viewer can notify only while it runs on a deck.
4. Runner-initiated notification of non-viewing decks is unresolved.
5. The platform owns delivery, permissions, rate limits, and system presentation.

## Details

### Permission

```toml
[caps."dev.lattice.deck.notify"]
version = 1
```

1. Declaring the capability requests permission to post notifications.
2. The operating system may impose a separate user consent step.
3. Lattice permission does not override system denial.
4. TBD: Does install review display system-consent dependency?

### Methods

| Method | Effect on this deck |
|---|---|
| `post(title, body)` | Show one system notification |

1. Calls are fire and forget.
2. Calls produce no worker-visible state.
3. TBD: What are maximum title and body lengths?
4. TBD: What rate limit applies per app, instance, or deck?
5. TBD: Can a notification carry an action or deep link?

### Content contract

1. Title and body are text strings.
2. TBD: Are markup, images, or custom layout supported?
3. Apps must not include secrets or hidden tracking identifiers.
4. TBD: Are notifications tagged or replaceable by instance?
5. TBD: Can an app withdraw or update a notification?

### Delivery boundary

```text
viewing deck:
  viewer event ─▶ post ─▶ notification on same deck

non-viewing deck:
  runner event ─▶ TBD ─▶ notification?
```

1. A viewer exists only on decks currently viewing the instance.
2. Therefore `post` cannot notify decks that do not render the viewer.
3. Agent approval and completion need a broader product mechanism.
4. TBD: How does a runner event notify decks that do not view the instance?
5. TBD: Is that mechanism a platform notification stream, a worker-to-deck capability call, or product state?

### System interaction

| System condition | Result |
|---|---|
| Permission granted | Notification may appear |
| Permission denied | Nothing appears |
| Focus or do-not-disturb mode | System controls presentation |
| Deck backgrounded | Platform-dependent |
| Notification center full | Platform-dependent |

1. `post` does not guarantee visual display.
2. Apps must not rely on notification delivery for correctness.
3. Critical shared state must remain visible in committed app state.
4. TBD: Can the app observe whether system permission was denied?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Long-running task completion | Secrets or credentials |
| Agent waiting for input when visible | High-frequency progress spam |
| Locally relevant device event | Shared chat or durable activity feed |

### Invariants

1. A post without the Lattice grant shows nothing.
2. System denial shows nothing.
3. Notification content is not synchronized to the worker as a platform effect.
4. Notification delivery is never required for correctness.

### Open questions

- TBD: What are length, rate, and concurrency limits?
- TBD: What actions can notifications carry?
- TBD: How does activation focus the originating instance?
- TBD: Are notifications persistent, time-sensitive, or critical on mobile?
- TBD: What is the cross-deck notification architecture for runner events?
