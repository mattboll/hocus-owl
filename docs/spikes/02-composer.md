# Spike 2 — The composer in iced: ghost text, input methods, a long draft

Issue #2 · 2026-11-21 · decision 0001 · code: `spikes/ui` (binary `composer`)

## Answer

**iced's stock `text_editor` does the composer, with one gap: it has no
undo.** The ghost text works without forking iced; dead keys, compose and
accented letters work; a 5,000-word draft stays fast; paste is plain text.
Undo/redo has to be written by us (an edit history over the editor's
actions), which is a known, bounded piece of work.

| Question | Result |
|---|---|
| Grey suggestion after "Bonjour" | **Works.** "Bonjour" → " Gérard," in grey, exactly where the text ends |
| Tab accepts | **Works.** Text becomes "Bonjour Gérard," |
| Escape refuses | **Works.** The suggestion goes and does not come back for the same text; Tab then inserts nothing |
| Nothing inserted without Tab | **Holds.** The suggestion is drawn, never put in the text |
| Dead keys | **Works.** `dead_circumflex e`, `dead_acute e`, `dead_diaeresis i` → "êéï" |
| Compose | **Works.** `Multi_key o e`, `< <`, `> >` → "œ«»" |
| Accented letters typed directly | **Works.** "été, œuvre, ça, «guillemets», Noël" |
| IBus preedit (an input method's text being composed) | **Not tested** (needs a real session with IBus); iced 0.14's `text_editor` handles the input method's preedit and commit events (source read) |
| 5,000-word draft | Loads in 12–16 ms; one keystroke costs 5–6 ms (p99 7.7 ms); moving to the start or end 5–6 ms; scrolling 5–7 ms |
| Undo / redo | **Missing** in iced 0.14's `text_editor`: to write |
| Paste from a browser | **Plain text, always**: iced reads only text from the clipboard, so HTML never comes in. Copy then paste inside the editor checked |

## How the ghost text is drawn

A `rich_text` laid over the editor in a `stack`, with the editor's font,
size, line height, padding and wrapping: the whole text in transparent ink,
then the suggestion in grey. Because both lay out the same text the same
way, the grey words fall exactly after the last character, wrapping
included (screenshot `docs/spikes/img/02-composer-ghost.png`). Tab and
Escape are the editor's own key bindings (`key_binding`), turned into our
messages only while a suggestion shows.

Cost: while a suggestion shows over a 5,000-word draft, a frame costs
7.4–9.6 ms instead of 5–6 (the overlay lays out the whole text again). A
suggestion only ever shows at the end of a line just typed, for a moment:
acceptable. Laying out only the last paragraph is the easy optimisation if
it ever matters.

**A trap found on the way:** the overlay must always be in the tree (empty
when there is no suggestion). Switching between "editor" and "editor in a
stack" changes the tree's shape, iced then rebuilds the editor's state, and
the editor loses the keyboard focus: after the first Tab, nothing typed
reached it any more. Keeping the structure stable fixed it.

## How it was measured

- Same bench as spike 1: Xvfb (1200×900), fresh `HOME`, no session bus, no
  GPU, CPU 0–3. Keys sent with xdotool to that Xvfb only; the editor's
  text printed after each check (F12).
- Timings: one change per frame (a character, a move, a scroll) and the
  interval between frames drawn back to back. Raw:
  `docs/spikes/raw/02-composer.jsonl`, `02-composer-keys.txt`.

| | wgpu on lavapipe | tiny-skia |
|---|---|---|
| One keystroke in a 5,000-word draft, p50 / p99 | 5.0 / 7.7 ms | 6.1 / 7.4 ms |
| A frame with the suggestion shown, p50 / p99 | 7.9 / 9.8 ms | 9.6 / 11.3 ms |
| Move to start/end of the draft, p50 / p99 | 5.1 / 6.9 ms | 6.1 / 9.5 ms |
| Scroll 3 lines, p50 / p99 | 5.0 / 7.0 ms | 6.1 / 6.7 ms |
| Memory | 153 MB | 31 MB |

## What could not be tested, and why

- **IBus preedit**: an input method needs a real session (IBus's daemon
  and its X11 or Wayland input method protocol); not started here, to
  stay off the maintainer's session. To try by hand: in the composer
  (`cargo run --release --bin composer`), switch to an IBus input method
  and type; the preedit should show underlined in place.
- **Rich paste**: no second program offered `text/html` on the test
  display. By construction it cannot come in: iced's clipboard reads text.

## What it means for 0001

The composer was iced's main risk. It holds: ghost text, keyboard and
long drafts are fine with stock widgets. Two pieces of work for the
product, both ours, neither needs forking iced: **undo/redo**, and laying
the suggestion out with the editor (already done here).
