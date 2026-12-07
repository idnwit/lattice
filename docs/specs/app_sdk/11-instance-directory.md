# Instance directory

Status: draft
Owns: the platform-owned worker instance metadata stream and the deck subscription policy used to discover extension-only instances.

Abstract: the worker publishes one instance directory so a deck can learn instance identity, mode, binding, lifecycle phase, package, and declared extension points without inferring instances from workspace placements. The directory is metadata, not app state; replication follows [../core/04-sync-protocol.md](../core/04-sync-protocol.md).

```mermaid
flowchart LR
    worker["worker instance registry"] --> stream["/instances sync stream"] --> deck["deck directory replica"]
    deck --> viewers["extension-only viewer attachments"]
```

## Directory stream

- ID-1: Every worker owns exactly one instance-directory stream named `/instances`.
- ID-2: The stream state is a map keyed by instance id.
- ID-3: The worker is the sole writer, and deck writes do not exist.
- ID-4: Stream resume, snapshot, and boundedness follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- ID-5: Removing an instance removes its directory entry in the same stream state.

## Instance record

| Field | Meaning |
|---|---|
| `iid` | Opaque worker-scoped instance identifier |
| `app` | Application id |
| `package` | Opaque identifier of the package selected by the worker |
| `mode` | `pane`, `project`, or `worker` |
| `project` | Opaque project identifier for project-bound instances, otherwise absent |
| `phase` | `starting`, `running`, `degraded`, `failed`, or `closing` |
| `params` | Canonical encoded create parameters, possibly empty |
| `extension_points` | Sorted declared extension point names from the manifest |

- ID-6: Instance and project identifiers use the same opaque encoding as [10-focus-composition.md](10-focus-composition.md).
- ID-7: Directory records never contain absolute worker paths, secrets, process output, or app state.
- ID-8: A record is present while the instance exists, including `failed` and `closing` phases.
- ID-9: Placement facts never appear in the directory; workspace state owns placements.
- TBD: what is the exact serialized schema and size bound of `params`?

## Deck subscription

- ID-10: The deck subscribes to `/instances` for the composition-selected worker.
- ID-11: Changing the composition-selected worker may drop the prior subscription after per-worker focus context is preserved.
- ID-12: Directory replication never creates, closes, or restarts an instance.
- ID-13: Directory replication never creates a workspace placement.

## Extension-only viewers

An extension-only viewer is a deck-local viewer attachment created only to evaluate extension fragments.

| Instance mode | Extension-only viewer attachment in v1 |
|---|---|
| `worker` | Attach while the instance is live and declares extension points |
| `project` | Attach while the instance is live and declares extension points |
| `pane` | No extension-only viewer; the focused main-surface viewer evaluates fragments |

- ID-14: Live has the meaning assigned by [10-focus-composition.md](10-focus-composition.md).
- ID-15: An extension-only viewer subscribes to the instance state stream needed to render its declared fragments.
- ID-16: An extension-only viewer never creates a main-surface placement.
- ID-17: The deck detaches an extension-only viewer when the record disappears, the instance stops being live, or the mode-specific attachment condition ends.
- ID-18: Viewer attachment policy is deck-local and never synchronizes back to the worker.

## Open questions

- TBD: does the directory include titles, attention counts, or other platform metadata needed by workspace chrome?
- TBD: may decks keep inactive-worker directory subscriptions warm for faster switching?
- TBD: what limits apply to instance count, record size, and extension-only viewer count?
