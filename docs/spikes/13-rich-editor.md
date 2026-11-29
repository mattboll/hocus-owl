# Spike 13 — Rich text in iced's `text_editor` (#104)

Issue #104 · 2026-11-29 · richer-writing.md 4.2, choices 6–8 · code:
`spikes/rich-editor`

## Answer

**Choice 7 holds on wgpu: iced's `text_editor`, the formats beside the
text, drawn by its highlighter, and the underline drawn over it from a
second layout.** A keystroke in a 2,000-line draft with 500 runs fits in a
frame. The underlines sit on their glyphs at 13, 16 and 20 px, in both
themes, across wrapped lines, accents, emoji and a resize. Dead keys and
compose work, and the runs follow them. Orca reads the text and says
"bold" on a bold letter. arboard reads the clipboard's `text/html` and
passes `cargo deny`.

Two costs to know. Toggling a format on a selection (Ctrl+B) has a p99
just over a frame, at 17.9 ms. The second layout takes about 90 MB on
2,000 lines. **tiny-skia fails the frame budget, but it fails it the same
way without any formats** (119 ms a keystroke). The cause is the
composer's editor growing inside a scrollable, not this choice.

| Point (4.2) | Result | Verdict |
|---|---|---|
| A keystroke within 16 ms, 2,000 lines, 500 runs, second layout included (wgpu) | near the top p50 9.1 / p99 13.2 / max 16.0 ms; near the bottom 8.8 / 12.6 / 15.4 ms | **holds** |
| Same, tiny-skia | 125 / 212 ms with formats, 119 / 246 ms without | **fails, but not because of the formats** (see below) |
| Ctrl+B on a selection, wgpu | p50 12.3 / p99 17.9 ms | holds at p50, p99 just over |
| Underline on its glyphs, to the pixel | 13, 16, 20 px, dark and light, wrapped line, accents, emoji, 900 → 520 → 900 px resize | **holds** (one nit: the space where a line wraps is underlined too) |
| Dead keys, compose | `êéï` with dead keys and `œ` with compose, typed after a bold "Gras": the run grew from 0..4 to 0..12 bytes; Backspace and Delete shrank it to 0..8 | **holds** |
| IBus preedit | needs a real session | **unchecked** (an input method's commit arrives as `Edit::Paste`, which the model handles) |
| Orca reads the text | AT-SPI: a multi-line `entry` with text, caret and per-run `weight`, `style`, `underline`, `fg-color`; Orca reads each line and says "bold" on Orca+F | **holds** |
| The clipboard's HTML crate | arboard 3.7.0 (MIT or Apache-2.0); with `wayland-data-control` it adds wl-clipboard-rs 0.9.5 (MIT or Apache-2.0). `cargo deny check` with the repository's deny.toml: advisories, bans, licences and sources ok. Reads `text/html` on X11 | **holds on X11**; on Wayland, unchecked |

## What was built

- **The model** (`model.rs`). Each line has a kind (paragraph, bullet,
  numbered, quote) and sorted runs: a byte range and its marks (bold,
  italic, underline, a palette colour, link). `edit()` reads the editor's
  cursor and selection before the action, lets `text_editor` perform it,
  then moves the runs:
  - an insertion shifts what follows, and the run that reaches the caret
    grows;
  - Enter splits a line, and the new line keeps its kind;
  - Backspace and Delete are measured from the cursor after the action, so
    graphemes and emoji need no guessing;
  - a selection is deleted first.

  Cost: 0.14 ms p50, mostly cloning the whole model, because the
  highlighter holds the previous `Arc`.
- **The highlighter** (`hl.rs`). Its settings carry the model; equality is
  its version number. A log of (version, first line changed) lets
  `update()` restart from the topmost line changed since the last version
  it saw, however many edits came between two frames. It draws:
  - colour and font weight and style from the runs;
  - the `> ` of a quote faint;
  - a list's mark in the account's colour.

  Spec palette, link in Bleu.
- **The underline** (`under.rs`). A cosmic-text `Buffer` uses iced's own
  font system and `to_attributes`, with the same font, size, absolute line
  height (rounded size × 1.3), width (the editor's minus its padding) and
  word wrapping. Bold and italic spans are set too, because they change
  widths. Each sync reshapes only the lines whose text or attributes
  changed, then walks `layout_runs()`. The segments are glyph x, width and
  baseline. A `canvas` drawn in a `stack!` over the editor draws them,
  rounded to the pixel, in the run's colour or the text's. Sync costs
  1.0 ms p50 and 1.25 ms p99 during typing.
- **Accessibility** (`a11y.rs`). iced 0.14 exposes nothing (spike 3).
  The window describes the editor as a `MultilineTextInput` whose children
  are `TextRun`s, one per stretch of a line with the same marks. Each run
  sets `font_weight`, `italic`, `underline` and `foreground_color`, and the
  caret is the text selection. Building the tree takes 1.7 ms p50 for 2,000
  lines.
- **Paste** (`offer`, Ctrl+V in the spike). `offer` puts a `<b>`, `<u>`
  and `<span style=color>` fragment on the clipboard with arboard
  (`set().wait().html()`). The spike's Ctrl+V reads it back with
  `get().html()` (84 bytes, exact), then pastes the plain text.

## The numbers

Spike 1's bench: Xvfb, a 900×700 window, a fresh `HOME`, no session bus,
no GPU (wgpu on lavapipe), CPU 0–3, release build. Each frame carries one
change. The interval between frames drawn back to back is what the change
costs (update + view + layout + draw). There are 300 keystrokes near the
top, 300 near the bottom (scrolled there) and 120 toggles of Ctrl+B on a
word. Raw: `docs/spikes/raw/13-rich-editor.jsonl`.

| ms, p50 / p99 / max | wgpu, formats | wgpu, plain editor | tiny-skia, formats | tiny-skia, plain |
|---|---|---|---|---|
| Keystroke at line 3 | 9.1 / 13.2 / 16.0 | 5.9 / 9.5 / 11.5 | 125 / 212 / 262 | 119 / 246 / 272 |
| Keystroke at line 1990 | 8.8 / 12.6 / 15.4 | 6.0 / 10.7 / 12.6 | 116 / 129 / 255 | 138 / 277 / 298 |
| Ctrl+B on a word at line 5 | 12.3 / 17.9 / 18.8 | — | 130 / 233 / 235 | — |
| Second layout's sync (typing) | 1.0 / 1.25 | — | 1.1 / 1.65 | — |
| The model's edit | 0.14 / 0.21 | — | 0.15 / 0.26 | — |
| Memory (RSS) | 334 MB | 237 MB | 198 MB | 115 MB |

- **What the formats add on wgpu:** about 3.3 ms a keystroke. The
  highlighter starts again from the changed line to the last one, because
  in a scrollable the editor's whole height counts as visible. Add the
  second layout (1 ms) and the model (0.15 ms). Lines whose attributes did
  not change are not reshaped. A real GPU should be faster than lavapipe.
- **Ctrl+B** reshapes the line in both layouts and re-highlights to the
  end: p99 17.9 ms. One dropped frame on a format toggle, not on typing.
  To bring it under a frame, `ui::history` and the bar can coalesce, and
  the highlighter can stop at the last line on screen (the editor's
  `bounds` are its whole height, so that needs the scrollable's viewport).
- **Memory:** about 90 MB for the second layout of 2,000 lines (glyph
  layouts and shaping kept per line). Lines with no underline or link only
  need their count of wrapped rows. Dropping their shaping after layout
  (or laying out only the underlined lines and taking the others' heights
  from a cheaper pass) should cut most of it.
- **tiny-skia:** about 120 ms a keystroke with or without formats. Spike
  2 measured 6 ms on 5,000 words with the editor scrolling itself. The
  difference is `height(Shrink)` inside a scrollable, as the product's
  composer does it (`composer/view.rs`): tiny-skia seems to draw the whole
  editor on every frame. This exists today, without this ticket, wherever
  the window falls back to tiny-skia with a long draft. It deserves an
  issue of its own.

## The underline, seen

`docs/spikes/img/13-underline-16-dark.png` (16 px, dark),
`13-underline-13-20-light.png` (13 and 20 px, light),
`13-underline-narrow.png` (after a resize to 520 px: the underlines follow
the new wrapping), and `13-underline-zoom.png` (16 px at 400 %: the line
sits one pixel band under the baseline, from the first glyph's left edge to
the last one's right edge, emoji included). All of them and the others (13,
16 and 20 px in both themes, the resize back to 900 px) are in the
session's scratchpad, `spike104/`.

- They hold across a wrapped line, accents (`été, œuvre, Noël`), emoji
  (`🎉`, `👍🏽` with its skin tone), italic, bold, the five colours and a
  link.
- **Nit for the product:** a run that wraps also underlines the space
  at the wrap point (visible at 20 px after "assez" and "accents :").
  Leave out a visual row's trailing whitespace glyphs.
- The editor and the second layout agree because both use iced's global
  `FontSystem`, the same attributes and an absolute line height. A
  relative line height (the composer's 1.65) needs the same rounding on
  both sides; the product sets it once and passes it to both.

## Input methods, Orca, paste

- **Dead keys and compose** (xdotool in Xvfb, `docs/spikes/raw/13-ime.txt`).
  F2 puts the caret after the bold "Gras". Dead circumflex + e, dead acute
  + e, dead diaeresis + i, then Compose o e, gave `Grasêéïœ`, with the bold
  run at 0..12 bytes. Then Backspace twice and Delete once gave `Grasêépuis`
  with the run at 0..8.
- **IBus** needs a real session's input method: not started, to stay off
  the maintainer's session. iced turns its commit into `Edit::Paste`,
  handled like any paste. The preedit is drawn by iced and never enters the
  text.
- **AT-SPI** (`docs/spikes/raw/13-atspi-text.txt`), read with libatspi on
  a private bus. The editor is an `entry`, `multi-line`, `editable`,
  `focused`, with 477 characters and its caret. Its attribute runs:
  - `Gras` {weight 700};
  - the long underlined run {underline single};
  - the link {underline, fg-color 47,123,234};
  - each colour word with its `fg-color`;
  - `Italique souligné` {style italic, underline}.
- **Orca** (`docs/spikes/raw/13-orca-speech.txt`), with spike 3's silent
  speech server. It said "Message entry Gras puis la suite", then each line
  in full on Down, and "bold" on Orca+F over the `r` of "Gras". One trap
  was found and fixed: the runs of one line must be linked
  (`next_on_line`/`previous_on_line`). Without that, Orca reads each run as
  a line ("Bonjour Gérard, voici ", then the underlined part alone).
- **Not checked:** what Orca says for a colour (AT-SPI carries `fg-color`
  as numbers; the spec wants the palette's name said, which is our tree's
  job), and the list's and quote's kinds. Line navigation by visual
  rows needs character positions in the runs (not set here, so Down on a
  wrapped line re-reads the logical line).
- **Paste:** arboard's `get().html()` read exactly what `offer` put on the
  X11 clipboard. On Wayland, arboard with `wayland-data-control` uses
  wl-clipboard-rs and needs the compositor's data-control protocol (ext or
  wlr). Without it, arboard falls back to X11 through XWayland. Not tried
  on the maintainer's compositor, to stay off his session.

## What holds up to port

- The model as written: runs per line in bytes, kinds, `set_marks`,
  `insert` / `split` / `delete`, and edits tracked from the cursor before
  and after the editor's action. Port it with unit tests. Indent and
  Unindent are left out (Tab becomes a list's depth in the product).
  `ui::history` must carry the model with the text.
- The highlighter, settings compared by version, and the version log that
  restarts from the topmost changed line.
- The second layout synced line by line on iced's `FontSystem`, and the
  canvas in a `stack!` that is always in the tree (spike 2's trap). Add:
  - trim trailing whitespace at a wrap;
  - keep only row counts for lines with nothing to underline (memory).
- The AccessKit description: `TextRun`s per marked stretch, with their
  formatting properties and linked on their line, plus the caret as the
  text selection. Add colour names and the kinds of lines.
- arboard 3 with `wayland-data-control`, MIT or Apache-2.0, passes `cargo
  deny`; to declare once in `[workspace.dependencies]`.
- Not to port: the bench and demo texts, `offer`, the F2/F12 keys.

**Recommendation:** go ahead with choice 7 on this design (no own editor
widget). Two separate items for the product: an issue for tiny-skia's
cost on a long draft in the grown editor (it exists today), and the Ctrl+B
p99 to keep an eye on in section 4.8's tests.
