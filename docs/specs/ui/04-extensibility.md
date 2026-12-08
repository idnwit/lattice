# 04 — Extensibility

Status: draft
Owns: the user-facing presentation and behavior of the generic mechanisms by which apps extend the shell.

Abstract: the shell is a pure generic interaction frame, and extending the UI means composing the mechanisms in this file, never growing app-specific branches. An app reaches the user through workspace panes, chrome extension fragments, host-rendered views, schema-driven settings and transient effects, and no mechanism names or special-cases any app. Each mechanism is owned contract-side by [../app_sdk/](../app_sdk/); this file owns only what the user sees and does with each.

## Extension regions

```text
┌────────────────────────────────────────────────────────────────────────────────┐
│ title bar — platform chrome                                                    │
├────────┬──────────────┬───────────────────────────────────────┬────────────────┤
│ rail   │ worker panel │ workspace                             │ tools panel    │
│        │ [E] compact  │ ┌───────────────────────────────────┐ │ [D] compact    │
│        │ fragments    │ │ tab bar — platform chrome         │ │ fragments      │
│        │              │ ├──────────────────┬────────────────┤ │                │
│        │              │ │ [A] main surface │ [A] host view  │ │                │
│        │              │ │ view-tree rows   │ browser/media  │ │                │
│        │              │ │ widgets, text    │ payload        │ │                │
│        │              │ ├──────────────────┴────────────────┤ │                │
│        │              │ │ [A] another pane placement        │ │                │
│        │              │ │ same instance, same tree          │ │                │
│        │              │ └───────────────────────────────────┘ │                │
│        │              │                                       │                │
│        │              │ panes split / move / resize           │                │
│        │              │                                       │                │
│        │              │ [A] app-extensible pane content       │                │
│        │              │                                       │                │
│        │              │                                       │                │
├────────┴──────────────┴───────────────────────────────────────┴────────────────┤
│ status bar — platform context · [B] app compact fragments                      │
└────────────────────────────────────────────────────────────────────────────────┘
 outside shell: [C] OS tray fragments · transient effects; settings placement TBD
```

| Region or mechanism | App contribution |
|---|---|
| [A] — workspace pane content | Main-surface view-tree nodes, including host-view payloads |
| [B] — status bar | Compact `@ext/statusbar` fragments |
| [C] — OS system tray | `@ext/tray` fragments |
| Settings editor | Schema-declared controls, never raw view-tree nodes |
| Transient effect presentation | Effect confirmation or system notification only |
| [D] — tools panel | Compact `@ext/tools` fragments composed by focus context |
| [E] — worker panel | Compact `@ext/workerpanel` fragments inside platform worker content |
| Title bar, rail, pane chrome | No app-defined contribution in v1 |

## Workspace panes

Workspace panes are the primary surface: when an instance main surface is placed, it renders into panes the user manipulates with the workspace methods in [01-workspace.md](01-workspace.md).

- XT-1: The frame guarantees each instance isolation, so one instance never draws into or reads another instance's pane.
- XT-2: The frame renders only confirmed state, so pane content never shows predicted or optimistic app output.
- XT-3: The frame routes focus and input to exactly one focused pane, and the user always sees which pane holds focus.
- XT-4: Pane lifecycle, splitting, closing, and reattach follow [01-workspace.md](01-workspace.md) unchanged for every app.

## Chrome extension points

Extension points are regions of deck chrome where an instance holds persistent compact presence, declared contract-side in [../app_sdk/09-extensions.md](../app_sdk/09-extensions.md). Focus-driven composition and empty-region behavior follow [05-focus-composition.md](05-focus-composition.md).

| Point | Where the user sees it |
|---|---|
| `tools` | Compact section inside the tools panel |
| `workerpanel` | Compact section inside the worker panel |
| `statusbar` | Compact item inside the status bar region of the shell |
| `tray` | System tray icon with a flat menu |

- XT-5: Fragments present compact: chrome owns sizing, tone, and spacing, and the fragment contributes content only.
- XT-6: A fragment looks and behaves as chrome, never as a miniature layout or a second workspace.
- XT-7: Chrome items do not require a workspace pane placement.
- XT-8: Activating a fragment item sends ordinary input events to the contributing instance.
- XT-9: Terminating an instance removes its contributed entries without asking the user to clean them up.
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

## Open questions

- TBD: how are items ordered when several instances share one chrome point, and may the user reorder or hide them?
- TBD: how does the settings editor present a setting whose stored value is invalid and therefore unapplied?
