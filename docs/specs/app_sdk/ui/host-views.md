# Host views

Status: draft
Owns: the viewer-facing contract for host-rendered views whose bytes or native behavior never enter WASM.

## Design

A host view is opaque view-tree data interpreted by the capability host on the deck.

```text
viewer emits HostView{capability, payload}
              │
              ▼
deck capability host decodes and renders natively
```

1. Core treats host-view payloads as opaque bytes.
2. The owning capability defines their schema and permission checks.
3. Host views access bytes or devices without copying them into viewer WASM.
4. Host views compose inside the normal view tree.
5. Input events still travel through the typed input-event contract.
6. Unsupported host views fail closed; their presentation is unresolved.

## Details

### Contract elements

| Element | Owner |
|---|---|
| `HostView` envelope | Platform view-tree runtime |
| Payload schema | Owning capability |
| Native rendering | Deck host for that capability |
| Permission checks | Capability host, with worker authority when remote |
| Loading and error treatment | Owning capability contract |

1. The viewer emits serializable data only.
2. The viewer never receives native handles, file descriptors, browser objects, or media frames.
3. Capability payload versions follow the owning capability major version.
4. TBD: How is payload versioning embedded in `HostView`?

### File-backed views

| View form | Input | Host behavior |
|---|---|---|
| `View::image(FileRef)` | Project file reference | Fetch and render image bytes |
| `View::media(FileRef, kind)` | Project file reference and media kind | Fetch and render audio or video |
| `View::web_file(FileRef)` | Project file reference | Render file content in a web preview |

1. `FileRef::latest(path)` follows the current file version.
2. The host reloads when the file etag changes.
3. File bytes never enter viewer WASM.
4. Read permission for `dev.lattice.fs` is required.
5. TBD: Which image, audio, video, and web-preview formats are supported?
6. TBD: What are maximum dimensions, duration, and byte limits?

### Browser host view

```rust
View::browser(port, path)
```

| `port` form | Meaning |
|---|---|
| `Port::Named(name)` | Declared port of the same instance |
| `Port::Detected` | Sole listener of the instance process tree |
| `Port::Fwd(port)` | Worker loopback port chosen under forwarding permission |

1. Browser connectivity uses the deck proxy contract in [deck-ports.md](deck-ports.md).
2. The page keeps a real localhost origin where supported.
3. Browser storage is isolated per view.
4. Cookies and storage never cross views, workers, or instances.
5. TBD: What browser controls, if any, can the viewer configure?
6. TBD: Can a viewer inspect page content or receive navigation events?

### Secret-bearing browser paths

1. A path may need a generated secret, such as `?token={secret.token}`.
2. The viewer must not learn the secret.
3. The candidate resolution is host-side and scoped to the viewing instance.
4. This mechanism is unresolved.
5. TBD: How does a secret-bearing browser path reach the deck host safely?

### Host-view lifecycle

```text
appears ─▶ host allocates native resource
updates ─▶ payload replaced or reapplied
leaves tree ─▶ host releases resource
```

1. Stable keys preserve host-view state where meaningful.
2. Changing the payload may reset media position, browser navigation, or preview zoom.
3. Apps must treat host-internal state as ephemeral.
4. TBD: Which host-view state survives tree reconciliation?
5. TBD: Can apps explicitly control playback, navigation, zoom, or reload?

### Permission matrix

| Host view | Required app-facing authority |
|---|---|
| Image, media, web file | `dev.lattice.fs` read for the project |
| Browser `Named` | Declared port belongs to the instance |
| Browser `Detected` | Listener belongs to the instance process tree |
| Browser `Fwd` | `dev.lattice.deck.ports` forward grant |

1. Host rendering never widens permissions.
2. A host-view payload naming another instance or project is invalid.
3. Worker authority decides remote access even if a deck check fails to catch it.

### Failure presentation

| Failure | Minimum behavior |
|---|---|
| Missing or unsupported capability | Fail closed without rendering content |
| Permission denial | Fail closed without exposing content |
| File loading | Capability-defined loading state |
| File missing or too large | Recoverable capability-defined error |

1. TBD: What exact loading and error presentation applies?
2. `.view(f)` defaults apply only where the capability exposes a `Got` value.
3. Host-view-local failures are not automatically app reducer errors.
4. TBD: Can apps customize host-view loading and error rendering?

### Invariants

1. File and media bytes never enter viewer WASM.
2. Browser views share no storage across instances.
3. Host views cannot widen the permissions of the calling instance.
4. Malformed host-view payloads never crash the deck.
5. Unsupported host views fail closed.

### Open questions

- TBD: What is the exact serialized envelope for capability id, version, and payload?
- TBD: Which host views are interactive and which events do they emit?
- TBD: What accessibility contract applies to image, media, and browser views?
- TBD: Can a host view be captured, copied, printed, or opened externally?
- TBD: What resource limits apply to concurrent browser and media views?
- TBD: How are host-view errors surfaced to apps that need custom recovery UI?
