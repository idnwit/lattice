# 13 — Input methods

Status: draft
Owns: how platform text input (input methods and dead keys) reaches the focused terminal or text field, and how composing text is shown.

Abstract: an input method turns several keys into text. The deck draws the unfinished text itself and sends only what the input method commits. Events are those of [../app_sdk/02-input-events-v1.md](../app_sdk/02-input-events-v1.md), and chords are those of [02-input.md](02-input.md) and [11-shortcuts.md](11-shortcuts.md).

```mermaid
stateDiagram-v2
    Idle --> Composing: composing text arrives
    Composing --> Idle: commit, cancel, or focus leaves
```

## Targets

- IME-1: The text targets are a focused terminal and a focused text field, including the project, add-worker, rename, and app `Input` fields.
- IME-2: The shortcut recorder is not a text target and never opens a composition.

## Committed text

- IME-3: Committed text reaches the focused target exactly once, whole, and in order with the keys around it.
- IME-4: A terminal receives a commit as one `key` event with a `character` name per Unicode scalar value, so combining marks follow their base letter.
- IME-5: A commit is never a `paste` event, so bracketed-paste markers never surround it.
- IME-6: A line break or tab inside a commit becomes the `enter` or `tab` key, and any other control character is dropped.
- IME-7: A text field appends a commit to its draft, without control characters.
- IME-8: Keys that an input method sends to the program, such as the backspaces of a Vietnamese rewrite, are delivered as ordinary keys in the order received.

IME-4 reuses the v0 `key` event: every viewer already understands it, so no vocabulary version and no event type is added.
A commit is sent as ordinary key events in order and relies on the ordered input stream that `work/input-stream` is adding.
A refusal at the bound of that stream is reported like any other refused input.

## Composing text

- IME-9: Composing text is drawn with an underline at the terminal cursor or at the field's insertion point.
- IME-10: Composing text is deck-local, enters no app state, and is never sent while composing.
- IME-11: The candidate window of the input method is placed at the terminal cursor or at the field's insertion point.
- IME-12: A composition that the input method cancels or empties sends nothing.

## Keys while composing

- IME-13: While composing, keys belong to the input method, so a key that still reaches the deck runs no chord and is not sent, except as IME-14 and IME-23 state.
- IME-14: A printable key without `ctrl`, `alt`, or `meta` that reaches the deck while composing replaces the composing text on Wayland and for a dead key, and elsewhere follows the composing text, which is sent first.
- IME-15: `Escape` that reaches the deck while composing drops the composition and does nothing else, and after a dead key it never inserts the accent.
- IME-16: Deck shortcuts work when nothing is being composed.

## Ending a composition

- IME-17: When the platform accepts the composing text, such as on a pointer press, the deck sends it once to the target that held it.
- IME-18: When focus leaves the target, or the target closes, the composing text is dropped and nothing is sent.

## Text the input method still holds

The deck cannot reset an input method, so after it drops a composition it reads each later update against the dropped text.

- IME-25: After such a drop, an update or commit that begins with exactly the dropped text has that beginning hidden.
- IME-26: What it adds after the dropped text belongs to the focused target.
- IME-27: Any other update or commit belongs to the focused target whole and ends the hiding, so an input method that rewrites the dropped text shows it in the new target; a commit, a platform accept, and a printable key reaching the deck outside macOS end the hiding too.

## Without an input method

- IME-19: `Ctrl` and `Alt` chords, keyboard protocol flags, `Shift+Enter`, key repeat, and AltGr characters behave as they do without this file.
- IME-20: A dead key composes as above, and a dead key followed by a key it cannot combine with sends the accent and then that key.
- IME-23: A dead key followed by `Escape`, `Backspace`, `Enter`, or a key with `ctrl`, `alt`, or `meta` drops the accent, and that key acts as usual, except as IME-29 states.
- IME-24: A chord that the keyboard composed with a dead key acts at once, with the modifiers of its press, as the letter that the composed character carries.
- IME-28: The platform reports only the composed character, so a chord is dropped, never guessed, where that character neither decomposes to one ASCII letter nor is one that only `Space` composes (`'` and `"`).
- IME-21: On macOS a printable key without `ctrl`, `alt`, or `meta` reaches its target through the platform text system, so the input source can compose it, except while Option is held as `alt` per SC-18 of [11-shortcuts.md](11-shortcuts.md).
- IME-22: On macOS holding a letter repeats it and opens no accent popup.

## A limit of input methods

- IME-29: An input method that composes the dead key itself, as Fcitx5 over XIM does while its plain keyboard engine is active, can keep the accent across a `ctrl` or `alt` chord, so that the next letter arrives accented, `Escape` or `Enter` inserts the accent, or an `alt` chord arrives as a composed letter.
- IME-30: The deck cannot reset that state and passes such text on unchanged, and `Backspace` or a pointer press after the chord discards the pending accent.

## Open questions

- TBD: how is composing text wrapped or shifted when it passes the right edge of a terminal?
- TBD: should a composition started while the viewer is scrolled return it to the live screen?
- TBD: can the deck offer surrounding text to input methods? It offers none, and GPUI 0.3 forwards no surrounding-text deletion on Linux.
