# 04 — Extensibility

Status: draft
Owns: the user-facing presentation and behavior of the generic mechanisms by which apps extend the shell.

Abstract: the shell is a pure generic interaction frame, and extending the UI means composing the mechanisms in this file, never growing app-specific branches. An app reaches the user through workspace panes, chrome extension fragments, host-rendered views, schema-driven settings, transient effects, and contributed chords, and no mechanism names or special-cases any app. Each mechanism is owned contract-side by [../app_sdk/](../app_sdk/); this file owns only what the user sees and does with each.

```mermaid
flowchart LR
    app["app instance"] -- "render()" --> tree["view tree"]
    tree -- "main surface nodes" --> pane["workspace pane"]
    tree -- "@ext/<point> fragment" --> chrome["chrome areas: statusbar, tray"]
    tree -- "host-view payload" --> host["host-rendered pane content"]
    app -- "manifest [settings]" --> settings["platform settings editor"]
    app -- "invoke(effect)" --> fx["transient deck effects"]
    app -- "manifest chords" --> chords["chord resolution"]
```

## Workspace panes

Workspace panes are the primary surface: every app instance renders its view tree into panes the user manipulates with the workspace methods in [01-workspace.md](01-workspace.md).

- XT-1: The frame guarantees each instance isolation, so one instance never draws into or reads another instance's pane.
- XT-2: The frame renders only confirmed state, so pane content never shows predicted or optimistic app output.
- XT-3: The frame routes focus and input to exactly one focused pane, and the user always sees which pane holds focus.
- XT-4: Pane lifecycle, splitting, closing, and reattach follow [01-workspace.md](01-workspace.md) unchanged for every app.

## Chrome extension points

Extension points are regions of deck chrome where an instance holds persistent compact presence, declared contract-side in [../app_sdk/09-extensions.md](../app_sdk/09-extensions.md).

| Point | Where the user sees it |
|---|---|
| `statusbar` | Compact item inside the status bar region of the shell |
| `tray` | System tray icon with a flat menu |

- XT-5: Fragments present compact: chrome owns sizing, tone, and spacing, and the fragment contributes content only.
- XT-6: A fragment looks and behaves as chrome, never as a miniature layout or a second workspace.
- XT-7: When several instances contribute to one point, each instance presents as its own compact item.
- XT-8: Activating a fragment item sends ordinary input events to the contributing instance, and nothing else distinguishes it from chrome.
- XT-9: Fragment presence dies with its instance, so terminating the instance removes its items without user action.
- XT-10: A deck lacking a chrome area shows nothing for that point, and the user sees no error or placeholder.

## Host-rendered views

Host-rendered views are pane contents the deck renders natively — browser pages, media, file previews — whose bytes never enter WASM per [../app_sdk/01-view-tree.md](../app_sdk/01-view-tree.md).

- XT-11: The frame wraps host-rendered content in the same pane chrome as any other pane, so open, close, split, and focus work unchanged.
- XT-12: Generic user affordances on host views are zoom and open-externally where the platform supports them.
- XT-13: The frame presents loading and recoverable-error states for host views in the pane's own surface.
- XT-14: Host-internal state such as media position or browser navigation is ephemeral, and the user does not expect it to survive pane recreation.
- XT-15: The frame owns only this presentation integration; payload kinds and input events stay in [../app_sdk/01-view-tree.md](../app_sdk/01-view-tree.md).

## Settings surfaces

Apps declare typed settings in their manifest per [../app_sdk/07-settings.md](../app_sdk/07-settings.md), and the platform renders a uniform editor from the schema alone.

- XT-16: Each schema control type maps to one standard control, so every app's settings look and behave identically.
- XT-17: The editor shows resolution precedence visually, marking whether a value comes from device, user, or schema default.
- XT-18: The user resets an override by returning a value to its lower-scope value, and the editor shows the fallthrough.
- XT-19: This mechanism is generic rendering only; product-detail editing flows are implementation-time detail, not spec content.

## Effect surfaces

Effects are fire-and-forget deck-local actions per [../app_sdk/08-effects.md](../app_sdk/08-effects.md), and the user observes them as transient confirmation, never as state.

| Effect | What the user observes |
|---|---|
| `write_clipboard` | A transient confirmation that the clipboard changed |
| `notify` | One system notification, owned in presentation by the operating system |
| `open` | The system handler opening the target, with a confirmation when resolution is ambiguous |

- XT-20: Effect presentation is chrome-owned and uniform across apps, including consent prompts and rate-limit feedback.
- XT-21: Effects never appear in any pane, never synchronize, and leave no visible residue once presented.

## Chord contribution

Apps declare chords in their manifest, and resolution of every chord lives in [02-input.md](02-input.md).

- XT-22: An app's chords are active exactly when one of its panes holds focus.
- XT-23: The user discovers contributed chords through the same visible UI paths as platform chords.
- XT-24: Conflicts resolve by the focus-aware rules in [02-input.md](02-input.md), never by app identity.

## Open questions

- TBD: how are items ordered when several instances share one chrome point, and may the user reorder or hide them?
- TBD: which generic affordances beyond zoom and open-externally apply to every host-rendered view?
- TBD: does the user see any indication when a deck drops a fragment for a chrome area it lacks?
- TBD: how does the settings editor present a setting whose stored value is invalid and therefore unapplied?
- TBD: may contributed chords appear in the command palette, and how are they namespaced visually?
