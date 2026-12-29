# Focus composition

Status: draft
Owns: the device-local render environment and focus-based visibility of extension surfaces.

Abstract: focus composition decides which extension fragments a deck renders for the instances of one worker. The deck derives a local focus context, passes it to viewers as render environment, and filters extension surfaces without changing shared state. Main-surface placements are unaffected, and product UI decides when a focus context exists.

```mermaid
flowchart LR
    focus["deck-local focus context"] --> env["RenderEnv"]
    state["synced state + env"] --> render["viewer render()"] --> tree["instance ViewTree"]
    focus --> filter["platform extension filter"]
    tree --> filter --> chrome["visible extension fragments"]
```

## Focus context

| Field | Meaning |
|---|---|
| `focused_instance` | Instance whose main surface is composition-focused, or none |
| `focused_project` | Project of the composition-focused context, or none |

- FC-1: Focus context is device-local workspace focus, not input focus.
- FC-2: Each worker has an independent focus context.
- FC-3: A focus context names at most one focused instance.
- FC-4: `focused_instance` and `focused_project` are independent; either may be present while the other is absent.
- FC-5: Product UI owns the concrete rules that produce or clear focus context.
- FC-6: Focus composition never infers a project beyond what the focus context names.

## Render environment

`RenderEnv` is logical input to `render` in addition to synchronized state.

| Field | Meaning |
|---|---|
| `instance` | Identity of the instance being rendered |
| `project` | Project binding of the instance being rendered, or none |
| `focused_instance` | Current focus-context instance, or none |
| `focused_project` | Current focus-context project, or none |

- FC-7: Instance and project references are opaque values scoped to their worker.
- FC-8: `RenderEnv` never contains absolute worker paths or secrets.
- FC-9: The deck computes `RenderEnv` locally.
- FC-10: A focus change re-renders affected extension fragments without a worker round trip.
- FC-11: `RenderEnv` changes never mutate synchronized state.
- FC-12: Different decks may render different extension trees for one instance because their focus contexts differ.
- FC-13: Rendering remains pure for identical state and environment per [01-view-tree.md](01-view-tree.md).
- FC-30: `RenderEnv` crosses the WASM ABI as the render-environment record of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md).

## Extension visibility

Visibility rules apply only to extension surfaces defined by [01-view-tree-surfaces.md](01-view-tree-surfaces.md).

| Instance mode | Extension fragments are eligible when |
|---|---|
| `worker` | The instance is live |
| `project` | The instance is live and its project equals `focused_project` |
| `pane` | The instance is live and equals `focused_instance` |

- FC-14: Live means the instance phase is `running` or `degraded`.
- FC-15: The eligibility table is exhaustive.
- FC-16: Absent references never compare equal to instance or project references.
- FC-17: Eligibility is evaluated independently for each extension fragment.
- FC-18: An ineligible fragment renders as absent even when the instance tree contains its subtree.
- FC-19: An eligible but empty fragment also renders as absent.
- FC-20: Eligibility never overrides the shape, lifecycle, or chrome-capability rules of [09-extensions.md](09-extensions.md).
- FC-21: Extension visibility rules never hide or show a main-surface placement.
- FC-22: Focus changes never create, close, restart, or mutate an instance.
- FC-23: Activating an extension fragment does not by itself change focus context.
- FC-24: Multiple decks may show different extension fragments for the same instance because eligibility is device-local.

## Composition consequences

| Focus change | Extension composition |
|---|---|
| Focus moves within one project | Project fragments remain eligible; pane fragments change |
| Focus moves to another project | Project fragments switch to the new project |
| Focus moves to an instance without a project | Only worker-mode fragments remain eligible |
| Focus context clears | Only worker-mode fragments remain eligible |

- FC-25: v1 evaluates only instances belonging to the composition-selected worker.
- FC-26: Fragment ordering and user customization follow EX-35, EX-36, and EX-37 of [09-extensions.md](09-extensions.md).
- FC-27: When required focus context is absent, the app omits the affected controls.
- FC-28: Focus fields in `RenderEnv` never alter main-surface nodes in v1.
- FC-29: Focus references are render context only and never authorize project-scoped capabilities.

## Open questions

- TBD: should `RenderEnv` include focus or selection of shell regions outside the workspace?
- TBD: should a compact mode or viewport width join `RenderEnv` for adaptive extension fragments?
