# 0001 — Rust, and iced for the window

Date: 2026-11-21 · Status: **approved** by the maintainer (2026-11-21), after the spikes of Sprint 1

## Question

Which language, and which toolkit draws the window: the account rooms,
the list, the reader, the composer, the settings?

## What bears on it

- **Simple, beautiful, fast.** The mockup is the reference look: the
  window takes the account's colour, a reading typeface for subjects and
  bodies, quiet motion. A list of tens of thousands of conversations must
  scroll without a hitch; the window opens in well under a second.
- **Linux first**, on Wayland, on GNOME, KDE and Hocuspanda alike. Not
  tied to Hocuspanda: it integrates through public interfaces (the tray,
  notifications), never by depending on it.
- **Accessibility.** Everything readable by Orca through AT-SPI; every
  gesture on the keyboard (Gmail's keys).
- **Input methods** for typing (dead keys, compose, IBus/Fcitx).
- **MIT, permissive dependencies only** (the rule Hocuspanda's decision
  0002 set: MIT, Apache-2.0, BSD, ISC, Zlib, Unicode…; MPL, LGPL and GPL
  each need a decision).
- **The HTML reader** has to sit inside this window (decision 0003).
- **One maintainer, agents doing most of the coding.** Fewer languages
  and fewer processes are worth a lot.

## Proposal

- **Rust.** One language for the sync engine, the store, the search, the
  MCP server and the window.
- **iced** for the window, built the way Hocuspanda's shell is
  (Hocuspanda decision 0005): iced's stock widgets plus a small kit of our
  own, a canvas only where the look draws. Its accessibility the way
  Hocuspanda's `hocus-a11y` does it: our own AccessKit tree, handed to
  AT-SPI by `accesskit_unix`. If that crate can be shared between the two
  projects, it is.
- **The HTML reader** is whatever 0003 picks, shown in the iced window as
  pixels (in-process or from a sandboxed reader process); no GTK window
  inside ours.

Confidence: high for Rust, medium for iced (high after spikes 1–3, below). iced is right for the list,
the rooms and the look; the two risks are the **composer** (rich editing,
ghost-text completion) and **embedding the reader**. Both are spikes
below, before the spec is approved.

## Why

- **Rust over Go.**
  - The bricks the catalogues picked are Rust and permissive:
    mail-parser, mail-builder, lettre, html5ever, ammonia, html2text,
    tantivy, async-imap / imap-codec, accesskit (pitfalls-content.md,
    "Bricks").
  - Hocuspanda is Rust: its widget kit, its AT-SPI bridge, its words
    catalogue and its test habits carry over.
  - Go has a fine IMAP library (go-imap v2, MIT, the catalogue read it),
    but its desktop toolkits are the weak part: Fyne and Gio do not match
    the mockup's look without much custom drawing, and their AT-SPI story
    on Linux is unclear [?]; GTK through gotk4 brings the same LGPL
    question as below [?].
- **iced over GTK4 / libadwaita.**
  - GTK4 is the most complete toolkit on Linux: AT-SPI built in, input
    methods, a rich text view, and WebKitGTK as the reader for free.
  - But libadwaita draws GNOME's look, not the mockup's; making it look
    like the mockup is fighting the toolkit. KDE users get a GNOME app.
  - The bindings (gtk4 0.11.5, libadwaita 0.9.2) are MIT, but they link
    libgtk-4 and libadwaita, which are LGPL-2.1-or-later [V crates.io;
    GTK's licence is LGPL]. An MIT application may link LGPL libraries
    dynamically and stay MIT; the LGPL then only asks that users can
    replace the library, which a system library allows. It is still
    outside the permissive list, so it needs its own decision.
  - GTK would be a second toolkit for the maintainer to master beside
    Hocuspanda's iced.
- **iced over Slint.** Slint 1.19 is licensed "GPL-3.0-only OR Slint
  Royalty-free 2.0 OR Slint Software 3.0" [V crates.io]. The royalty-free
  licence is not permissive: it forbids embedded use and asks for an
  "About Slint" screen or a badge on the download page [V
  slint.dev/terms-and-conditions]. A fork of an MIT application would
  inherit those strings. Excluded under the permissive rule.
- **iced over egui.** egui (0.37, MIT OR Apache-2.0) is quick to build
  with and has AccessKit [?], but it is immediate-mode: every frame
  redraws, and a calm, typographic, animated look like the mockup's is
  harder to reach than in iced.
- **iced over a web UI (Tauri).** Tauri 2.12 (Apache-2.0 OR MIT) would
  turn the HTML mockup almost directly into the window, and its web view
  gives HTML mail, accessibility and input methods at once. Against it: on
  Linux its web view is WebKitGTK (LGPL, several processes, memory)
  [?: version and process model to measure], two languages and an IPC
  boundary for every list and every gesture, and the speed of a 50,000-row
  list depends on careful virtualisation in the page. It is the serious
  alternative: if the spikes show iced cannot do the composer or the
  reader well, Tauri is the fallback, not GTK.

## The maintainer's answers (2026-11-21)

- **The mockup's look**, not GNOME's native look: GTK4/libadwaita is
  out as the window's toolkit. Rust and iced stand, subject to the
  composer and list spikes.

## What the spikes found (2026-11-21)

Spikes 1–3 (docs/spikes/01-list.md, 02-composer.md, 03-orca.md), headless,
iced 0.14.0:

- **The list** holds 50,000 conversations once virtualised (only the rows
  on screen built): 7.3 ms a frame while scrolling (p99 10.5 ms) and
  7.6 ms a `j`, on wgpu over Mesa's CPU Vulkan, with no GPU at all; the
  same with 1,000 or 50,000 rows. Not virtualised: a second a frame and
  2.5 GB. tiny-skia (CPU) costs about 140 ms a full-window frame: wgpu is
  the renderer, tiny-skia the fallback. The Tauri comparison is not run
  (WebKitGTK 4.1's development files are not installed).
- **The composer** works with the stock `text_editor`: the grey
  suggestion (a `rich_text` laid over the editor), Tab and Escape, dead
  keys, compose, accented letters, 5,000 words at 5–6 ms a keystroke,
  plain-text paste. **No undo in iced 0.14's editor**: ours to write. The
  overlay must stay in the tree, or the editor loses its focus. An input
  method's preedit was not tried (needs a real session).
- **Orca** reads the window, the list and its size, each row as `j`/`k`
  move, and the reader's link, from our AccessKit tree through
  `accesskit_unix`. The table's row/column counts and the heading's level
  did not come out through AT-SPI: to check before the reader is built.

Confidence in iced: **high**, from medium. What remains is ours to build
(virtualised list, ellipsis, undo), not a fork of iced; the reader's
embedding is spike 5's.

## What would change it

- The composer spike fails (no usable rich editing or ghost text in iced
  within reasonable effort) → Tauri, or a GTK composer window.
- 0003 picks WebKitGTK and it cannot be shown inside an iced window
  without a GTK container → the reader as a separate window is
  unacceptable, so the balance tips to GTK4 or Tauri.
- The maintainer accepts the LGPL for GTK and prefers GNOME's look over
  the mockup's → GTK4.

## Spikes that settle it

1. **The list.** iced, 50,000 fake conversations, the mockup's row,
   keyboard navigation and checkboxes: cold start, memory, frame time
   while scrolling. Same screen in Tauri for comparison. (Settles
   "fast".)
2. **The composer.** iced: a text editor with the mockup's ghost-text
   completion (grey suggestion, Tab accepts), dead keys and an IBus input
   method, a 5,000-word draft, paste from a browser (as plain text). Does
   it hold without forking iced? (Settles the main risk.)
3. **Orca.** The list and the reader read by Orca through our AccessKit
   tree: names, roles, selected row, unread state. (Settles
   accessibility.)
4. **The reader inside.** Shared with 0003's bake-off: the chosen
   renderer's output in an iced window, links clickable, text selectable.

## Evidence

- Versions and licences read on crates.io, 2026-11-21: iced 0.14.0 MIT;
  gtk4 0.11.5 MIT; libadwaita 0.9.2 MIT; slint 1.19.0 "GPL-3.0-only OR
  LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0";
  egui 0.37.0 MIT OR Apache-2.0; tauri 2.12.7 Apache-2.0 OR MIT; wry
  0.57.3 Apache-2.0 OR MIT; accesskit 0.25.2 MIT OR Apache-2.0. [V]
- iced 0.14.0 (7 December 2025) added input method support (preedit,
  candidate position) and made its `input_method` module public; its
  release notes say nothing of accessibility
  ([release](https://github.com/iced-rs/iced/releases/tag/0.14.0)). [V]
- iced exposes no accessibility tree; Hocuspanda's shell builds its own
  AccessKit tree and hands it to AT-SPI through `accesskit_unix`
  (Hocuspanda docs/design/screen-reader.md). [V]
- Slint's royalty-free licence: desktop, mobile and web only, not
  embedded; show `AboutSlint` or the badge; do not expose Slint's APIs
  ([terms](https://slint.dev/terms-and-conditions)). [V]
- wry's child web view is X11-only with winit; on Wayland it needs a GTK
  container (pitfalls-content.md CONT-61). [V]
