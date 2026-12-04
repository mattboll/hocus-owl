# Sprint 11: the tickets

The milestone "Sprint 11 — Smoothness and polish", in the order to build
them. Their spec: [smoothness.md](smoothness.md), once the maintainer
approved it (its open questions answered) and the mockup's "Au Sprint 11"
view. Each is one agent's lot on a branch `<type>/<name>` from
`sprint/11`, merged into it once the tests of what it changes pass
(`CLAUDE.md`, Workflow and Budget). Sizes: S (an hour or two), M (half a
day), L (a day). Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| all | the spec's open questions (smoothness.md, at its top) | the maintainer |
| #203 | a screenshot of what he saw (question 10) | the maintainer |
| #128 | the go to time a copy of the Gmail test account (question 3) | the maintainer |
| #82 | a look at the chosen mark on his own bar, light and dark, at 16 px | the maintainer, at the acceptance |

## The order

| # | Ticket | Needs | Beside (two at most at once) |
|---|---|---|---|
| 0 | smoothness.md and the mockup's "Au Sprint 11" view | — | — |
| 1 | #179, the window near idle during a copy | — | #201 or #159 |
| 2 | #128, the first copy's time | #179 (its measurement test, the window's share) | #201, #159 or #82 |
| 3 | #201, double and triple click in the reader | — | any lot but #202 |
| 4 | #202, a long conversation opens on the mail to read | #201 (both in the reader) | #159, #82 |
| 5 | #203, the quote folded or left out | — | #201, #202, #82 |
| 6 | #159, the empty inbox's drawing | #179 (no frames at rest: the sidebar's motion rules) | #201, #202, #203 |
| 7 | #82, the owl at small sizes | the mark chosen (question 12) | any lot but #159 (both in the kit's icons) |
| 8 | acceptance, cleanup | all | — last |

#179 and #128 share the daemon's sync and the measurement; #201 and #202
share `owl-window/src/reader/` and owl-reader; #159 and #82 both add
SVGs to the kit; the others touch different crates.

## 0. The spec and the mockup

**What**: smoothness.md, these tickets, the roadmap's row, the mockup's
"Au Sprint 11" view (S45 to S49, the owl's page).
**Done when**: the maintainer answered the open questions and checked
the view.
**Size**: M

## 1. The window near idle during a copy (#179)

**What**: smoothness.md section 1: `changed` paced while a copy runs and
carrying its kinds (owl-link, the daemon's `follow`); the window reading
only what a kind can have changed (`app/linked.rs`, `Reader::places`
callers, `sending.read`); no spinner frames while copying
(`app/moving.rs`, `sidebar::spinning`); arrivals animated on the visible
page only (`list/moves.rs`).
**Start from**: `crates/owl-daemon/src/daemon.rs` (`follow`),
`crates/owl-link/src/message.rs` (`Event::Changed`),
`crates/owl-window/src/app/linked.rs`, `app/moving.rs`,
`sidebar/mod.rs`; the measurement test of the spec (section 1.1).
**Done when**: section 1.4's numbers on the bench, and section 1.5's
tests.
**Size**: L

## 2. The first copy's time (#128)

**What**: smoothness.md section 2: text folded once for the index and
set-apart; the extractor serving attachments in turn; the panel's days;
the Gmail test account's rates (question 3).
**Start from**: `crates/owl-daemon/src/writer.rs`, `crates/owl-apart/`,
`crates/owl-store/src/fold.rs`, `crates/owl-daemon/src/extract.rs`,
`crates/owl-sync/tests/copy_kills.rs` (`copy_speed`).
**Done when**: section 2.4's numbers; the ticket reports the test
account's rates per phase.
**Size**: M

## 3. Double and triple click in the reader (#201)

**What**: smoothness.md section 4.
**Start from**: owl-reader's selection (#198's drag),
`crates/owl-window/src/reader/`.
**Done when**: section 4.3's tests; the maintainer tries it by hand.
**Size**: M

## 4. A long conversation opens on the mail to read (#202)

**What**: smoothness.md section 5.
**Start from**: `crates/owl-window/src/reader/page.rs` (`Reveal`, the
folds), the notification's and the search's open paths.
**Done when**: section 5.3's tests; shots beside the mockup's S47.
**Size**: M

## 5. The quote folded or left out (#203)

**What**: smoothness.md section 6.
**Start from**: `crates/owl-window/src/composer/` (`view.rs`'s quote,
`described.rs`), `crates/owl-compose/src/quote.rs`, the draft's record
in owl-store's journal.
**Done when**: section 6.3's tests; shots beside the mockup's S48.
**Size**: M

## 6. The empty inbox's drawing (#159)

**What**: smoothness.md section 3, the drawing chosen (question 5).
**Start from**: `crates/owl-window/src/list/` (the empty list),
`ui::icon`; the mockup's `empty11SVG`.
**Done when**: section 3.3's tests; shots beside the mockup's S45.
**Size**: S

## 7. The owl at small sizes (#82)

**What**: smoothness.md section 7, the mark chosen (question 12): the
tray's pixmaps, the head strip, notifications, `packaging/icons`.
**Start from**: `crates/owl-daemon/src/tray/`, the window's head strip,
`packaging/icons/hicolor/`; the mockup's `MARKS.d1` to `d3`.
**Done when**: the maintainer recognises it at 16 px on his own bar,
light and dark.
**Size**: M

## 8. Acceptance, cleanup

**What**: `docs/acceptance/sprint-11.md`, a cleanup pass on the
sprint's diff, the full suite.
**Size**: S
