# Sprint 11: the tickets

The milestone "Sprint 11 — Smoothness and polish", in the order to build
them. Their spec: [smoothness.md](smoothness.md), approved with the
maintainer's answers of 2026-12-04, and the mockup's "Au Sprint 11" view. Each is one agent's lot on a branch `<type>/<name>` from
`sprint/11`, merged into it once the tests of what it changes pass
(`CLAUDE.md`, Workflow and Budget). Sizes: S (an hour or two), M (half a
day), L (a day). Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| #128 | a re-import of an account, noting what feels slow (not the budget) | the maintainer, at the acceptance |
| #82 | his owl, vectorised, installed: a look at it on his own bar, light and dark, at 16 px | the maintainer, at the acceptance |

## The order

| # | Ticket | Needs | Beside (two at most at once) |
|---|---|---|---|
| 0 | smoothness.md and the mockup's "Au Sprint 11" view | — | — |
| 1 | #179, the window near idle during a copy | — | #201 or #159 |
| 2 | #128, the first copy's time | #179 (its measurement test, the window's share) | #201, #159 or #82 |
| 3 | #201, double and triple click in the reader | — | any lot but #202 |
| 4 | #202, a long conversation opens on the mail to read | #201 (both in the reader) | #159, #82 |
| 5 | #203, the quoted history folds in the reader | #202 (both in owl-reader and the reader's page) | #159, #82, #204 |
| 6 | #159, the empty inbox's drawing | #179 (no frames at rest: the sidebar's motion rules) | #201, #202, #203 |
| 7 | #82, the owl at small sizes (the maintainer's owl, vectorised) | — | any lot but #159 (both in the kit's icons) |
| 8 | #204, the Linux-only crates under a target cfg | — | #82, #203 (touches every crate's Cargo.toml: alone when it merges) |
| 9 | acceptance, cleanup | all | — last |

#179 and #128 share the daemon's sync and the measurement; #201, #202
and #203 share `owl-window/src/reader/` and owl-reader, one after the
other; #159 and #82 both add
SVGs to the kit; the others touch different crates.

## 0. The spec and the mockup

**What**: smoothness.md, these tickets, the roadmap's row, the mockup's
"Au Sprint 11" view (S45 to S49, the owl's page).
**Done when**: the maintainer answered the open questions (done,
2026-12-04) and checked the view.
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
the Gmail test account's rates (a read-only copy, timed per phase).
**Start from**: `crates/owl-daemon/src/writer.rs`, `crates/owl-apart/`,
`crates/owl-store/src/fold.rs`, `crates/owl-daemon/src/extract.rs`,
`crates/owl-sync/tests/copy_kills.rs` (`copy_speed`).
**Done when**: section 2.4's numbers; the ticket reports the test
account's rates per phase. The issue closes after the acceptance's
re-import, not on #179 alone.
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

## 5. The quoted history folds in the reader (#203)

**What**: smoothness.md section 6: in each mail of a conversation, the
quoted earlier messages (HTML containers, attribution lines, `>` text)
fold to one line, folded by default; forwards kept whole.
**Start from**: `crates/owl-reader/` (`engine/plain.rs`'s quote levels,
`engine/inspect.rs`), `crates/owl-sanitize/` (`gmail_block.rs`,
`signature.rs`), `crates/owl-window/src/reader/`; CONT-10, CONT-33,
CONT-40.
**Done when**: section 6.4's tests on invented fixtures; shots beside
the mockup's S48.
**Size**: L

## 6. The empty inbox's drawing (#159)

**What**: smoothness.md section 3: the owl asleep under the moon, the
inbox only, a 2 s motion when it empties, then still.
**Start from**: `crates/owl-window/src/list/` (the empty list),
`ui::icon`; the mockup's `empty11SVG`.
**Done when**: section 3.3's tests; shots beside the mockup's S45.
**Size**: S

## 7. The owl at small sizes (#82)

**What**: smoothness.md section 7, decided: the maintainer's owl,
vectorised (`mockups/icons/owl.svg`), simplified below 48 px
(`mockups/icons/owl-16.svg`, `owl-22.svg`, `owl-24.svg`, `owl-32.svg`,
and each with its dot: `owl-N-new.svg`, `owl-N-important.svg`,
`owl-N-reconnect.svg`). The ticket installs them wherever today's owl
is used, rendering the PNGs from them:
- `crates/owl-daemon/src/tray/pixmap.rs`: the tray's pixmaps per `Dot`
  (`pixmaps`), the notifications' `badge` (used by
  `crates/owl-daemon/src/notify/mod.rs`, `icon`), `launcher_svg` and
  its test that writes `packaging/icons/hicolor/`;
- `packaging/icons/hicolor/{16x16,24x24,32x32,48x48,64x64,128x128,256x256}/apps/hocus-owl.png`
  and `scalable/apps/hocus-owl.svg` (named by `Icon=hocus-owl` in
  `packaging/hocus-owl.desktop` and `packaging/hocus-owl-daemon.desktop`,
  listed by `packaging/deb/check.sh`);
- the window's head strip: `crates/owl-window/src/ui/icon.rs`
  (`Icon::Owl`), drawn by `crates/owl-window/src/app/view.rs` (`header`).
**Start from**: those files; the mockup's `MARKS.o5`, `OWL5` and
`o5px` (which drawing for which size).
**Done when**: the maintainer recognises it at 16 px on his own bar,
light and dark.
**Size**: M

## 8. The Linux-only crates under a target cfg (#204)

**What**: smoothness.md section 8, from docs/spikes/14-macos.md: no
behaviour change on Linux.
**Start from**: the workspace's `Cargo.toml` files, the crates using
zbus, Wayland, `unshare`, the tray, GNOME's accounts.
**Done when**: the full suite, `cargo deny`, `cargo machete` and clippy
pass on Linux; what `cargo check --target aarch64-apple-darwin` still
refuses is listed in the study.
**Size**: M

## 9. Acceptance, cleanup

**What**: `docs/acceptance/sprint-11.md` (with the maintainer's
re-import of an account, noting what feels slow, for #128), a cleanup
pass on the sprint's diff, the full suite.
**Size**: S
