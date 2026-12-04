# Sprint 11: smoothness and polish

Status: **approved** (the maintainer's answers of 2026-12-04 below), with the mockup's
"Au Sprint 11" view (scenarios S45 to S49, and the owl's page). Tickets:
[sprint-11-tickets.md](sprint-11-tickets.md). Built on
[copy](copy.md) (sections 6 and 10: the first copy, its budget, what the
background process reports), [window-reading](window-reading.md) (the
list, the reader, its folds), [writing](writing.md) (section 2: the
quote under a reply; section 4: drafts on the server), [daily-use](daily-use.md)
(section 7: the dot) and [opening](opening.md) (section 6: motion,
reduced motion). Pitfalls SYNC-50, SYNC-51, SYNC-52, CONT-10, CONT-33, CONT-40.
Needs §3 (no AI; the server is the truth), §6.

## Decided (2026-12-04)

The maintainer's answers to the spec's twelve questions; the sections
below follow them.

1. **#179**: (b) `changed` paced while a copy runs, and carrying what
   kind of change it was, so the window reads only what can have
   changed. Target: under 5 % of a core on average, at most 2 store
   reads a second (section 1.4). The counts kept by the writer (c) only
   if `places` still costs more than 50 ms on a 100,000-message store
   once (b) is in.
2. **The spinner**: (b) none while a copy runs; the copy's figure
   ("1 240 / 8 000") changes once a second and nothing turns.
3. **#128**: (a) the ticket's agent times a copy of the Gmail test
   account (read-only, as every copy is) and reports bytes a second per
   phase; never a real account.
4. **#128, what "slow" was**: he does not remember; it was not the
   2 GB-a-day budget. Section 2.4's targets stand, and the acceptance
   adds: re-import an account and note what feels slow. #128 does not
   close on #179 alone.
5. **#159**: (a) the owl asleep on its branch, under the moon.
6. **#159, where**: the inbox only; the other empty lists keep their
   line.
7. **#159, motion**: (b) a 2 s motion when the inbox empties, then
   still; with reduced motion, still from the start.
8. **#201**: (a) a triple click selects the paragraph (a block: a
   paragraph, a list item, a table cell).
9. **#202**: (a) the mail a notification or a search hit opened, else
   the oldest unread, else the last; the page opens there directly; once
   he scrolled, nothing moves it.
10. **#203 was misread**: the trouble is in the **reader**, not the
    composer (the composer's quote folds and works). The issue is
    rewritten: in each mail of a conversation, the quoted earlier
    messages fold to one line, folded by default; a press unfolds them;
    the new text and its signature stay visible; a forwarded mail is
    kept whole. Section 6 is rewritten for it; the composer's ✕ is
    dropped.
11. (Was the composer's quote: dropped with question 10.)
12. **#82**: D1, the amber token; then turned down the same day (section 7):
    a second round, E1 to E6, turned down too; a third, F1 to F5 and
    G1 to G3, turned down too; a fourth, T1 to T4 (the owl's talons
    holding an envelope, in line art), to choose among.

Added to the sprint: **#204**, the Linux-only crates under a target
`cfg` (section 8).

## In one page

Sprint 11 makes what is there feel finished. Two tickets come from
measuring (#179, #128), four from using it every day (#159, #201, #202,
#203), one is the mark (#82), and one keeps a later macOS build possible
(#204).

| Scenario | What this sprint gives it |
|---|---|
| S1, S2 (the copy) | The window stays near idle while an account copies; the copy says how many days the budget makes it last (#179, #128) |
| S45 (new) | "Rien n'attend": an empty inbox shows the owl asleep, no words (#159) |
| S46 (new) | "Un mot, une ligne": double click a word, triple click a paragraph, in the reader (#201) |
| S47 (new) | "Ouvrir sur le mail à lire": a long conversation opens on the top of the first unread mail (#202) |
| S48 (new) | "L'historique replié": in the reader, each mail's quoted earlier messages fold to one line (#203) |
| S49 (new) | "La chouette, en petit": T1 to T4, talons holding an envelope in line art, drawn small first, at 16 to 32 px on dark, light and coloured bars in the ink of each, with each dot, 16 and 22 px at 4x, the large one at 96 and 256 (#82) |

## 1. The window burns a core while an account is copied (#179)

### 1.1 Measured

On the bench (owl-bench's Dovecot behind the Gmail layer, FakeGoa),
release builds, the window on a private Xvfb display with the CPU
renderer (`ICED_BACKEND=tiny-skia`), a subscriber on the socket counting
`changed`, CPU read from `/proc/PID/stat` and `/proc/PID/task/PID/stat`
every 2 s, `perf record` on the window and on the daemon. Corpus written
by the test: invented mail in `example.com`, 2 to 42 KB, one in ten with
a text attachment, conversations of four.

| | 3,000 messages, 70 MB | 8,000 messages, 187 MB |
|---|---|---|
| Copy, window closed | 12.1 s | 28.7 s |
| Copy, window open | 12.1 s | 32.8 s (14 % slower: it takes CPU from the writer) |
| `changed` events | 3,302 (1.1 a message: bodies, attachments' texts) | 8,804, 270 to 400 a second |
| Window before the copy, and 10 s after | 0 % | 0 %, 1 % |
| Window during the copy | 153 % of a core | 163 % of a core |
| of which the main thread (view, layout, drawing) | 71 % | 69 % |
| of which the other threads (store reads) | 82 % | 94 % |

One read, on the 8,000-message store after the copy: `Reader::places`
(the sidebar's counts) **24 ms**, `Reader::list(Inbox)` **14 ms**. Each
`changed` starts `places`, the list, `sending.read` (the outbox's kept
records), the open conversation and a search in progress; each is
coalesced (one in flight, one more after), so at 300 events a second they
run back to back: about one core of reads for the whole copy. `perf`: the
worker threads are in SQLite (`sqlite3VdbeExec`, the B-tree), and in
`owl_store::lists::listing`'s sort.

The main thread: during the headers phase, with **2** `changed` a
second, it was already at 87 %. Two things ask for frames: the sidebar's
spinner while an account is `Copying` (`sidebar.spinning`, so
`Window::moving()` subscribes to `window::frames()` for the whole copy),
and the list's arrivals (`list::moves`'s entering rows, re-keyed in a
`HashMap` of `Key` on every reload). With the CPU renderer most of it is
tiny-skia rasterising; on the maintainer's GPU the drawing is cheaper,
which matches his `top -H` (the time in the blocking threads): the reads
are the main cost on his machine, the frames the second.

### 1.2 Why

- `changed` follows every move of the change feed, unpaced; during a
  copy almost none changes what the window shows (a body or an
  attachment's text for a message already listed).
- The window rereads everything on each.
- A spinner animates for as long as a copy lasts: days on a real
  account.

### 1.3 Rules

- **Paced while a copy runs**: the daemon sends an account's `changed`
  at most once a second while its copy is in the `Recent` or `Rest`
  phase, and at once otherwise. None is lost: the last `seq` of the
  second is sent.
- **Said what changed**: `changed` carries what kinds moved since the
  last one: `rows` (a message added, removed, or moved between lists),
  `flags` (read, important, labels), `content` (bodies, attachments'
  texts, index entries only). The window reads: `rows` and `flags`, the
  counts, the list, the open conversation and a search; `content` alone,
  the open conversation if one of its messages became whole, and a search
  in progress; nothing else. An old window that ignores the field reads
  everything, as today (the link's version says which).
- **A new mail and a gesture show at once**: a message that arrives by
  IDLE, a gesture's result, an undo are `rows`/`flags` and never wait
  for the pace.
- **No frames for a copy**: no spinner (decided); the sidebar shows the copy's
  figure, updated with the once-a-second `sync` event; no spinner while
  `Copying`. Arrivals in the list animate only rows that enter the
  visible page.
- Logs: a count of `changed` sent per account per minute at `debug`,
  never what changed in a message.

### 1.4 Numbers to reach

On the bench's 8,000-message copy, the window open on the inbox, the GPU
renderer or lavapipe (`nogpu`, as the list's budget runs):

- the window **under 5 % of a core on average** over the copy, and under
  1 % with the window hidden;
- **at most 2 store reads a second** from the window during the copy;
- the copy within 5 % of its time with the window closed;
- a mail appended to INBOX during the copy shows in the list within
  1 s of the daemon storing it.

### 1.5 Tests

- `owl-daemon`'s `sync::`: a copy of 3,000 messages counts the
  `changed` a subscriber gets (at most one a second while copying, plus
  one per new mail), each with its kinds; a mail appended mid-copy gets
  its own at once.
- `owl-window` (`linked::` or a new `copy::`): the window's tasks driven
  with `common::drive` against the bench's daemon during a copy count the
  store reads per kind; `content`-only events start none of `places`,
  `list`, `sending.read`.
- The budget, on purpose (not in CI), as `budget::` runs: the same copy
  with the real window on Xvfb (`nogpu`), its CPU sampled; the
  measurement test of this spec, kept in the ticket's branch as
  `#[ignore]`.

## 2. The first copy of an account felt slow (#128)

### 2.1 Measured

The same bench runs as section 1.1. With the window closed the copy
goes at **6.5 MB/s, 280 messages a second**; the daemon at 107 % of a
core, **the writer thread 84 % of its samples** (`perf -e task-clock`):

| Where the writer's time goes | Share |
|---|---|
| Text folding for the index and the set-apart checks (`owl_store::fold`, `owl_apart::fold`, Unicode normalisation, `StrSearcher`) | 28 % |
| `owl_apart::*` (rules matched against each message's text) | 6 % |
| SQLite and FTS5 (inserts, the index's merges) | 21 % |
| The kernel (writes, memory) | 7 % |
| Other (parsing, allocation, hashing) | 38 % |

The extractor runs as one process per attachment (fork and exec of a
33 MB daemon): about 5 % of the daemon's time at one attachment in ten.
The headers phase lists 8,000 messages in about 2 s: **the inbox is
readable within seconds**; the whole time is the bodies.

### 2.2 What is by design, what is not

- **By design**: the budget, 2,000 MB per rolling 24 hours per account
  (`daily-budget-mb`, copy.md section 6), under Gmail's 2,500 MB a day of
  IMAP download (SYNC-50): a 10 GB account takes at least five days;
  at most two connections (SYNC-51). Gmail's own rate, which only the
  test account can measure (decided: the ticket times it).
- **Not**: the window taking 14 % of the writer's CPU (#179); folding
  the same text twice (the index's fold and set-apart's), which the
  writer could do once per message; one process per attachment where a
  long-lived extractor would serve them in turn.
- What the maintainer felt on 2026-11-24 (release of sprint/7) he does
  not remember, and it was not the budget: the window's load (#179) is
  one candidate; the re-import at the acceptance looks for the others.

### 2.3 Rules

- The copy panel, from "Avant de copier" on, says the days the budget
  makes the copy last ("environ 6 jours, 2 Go par jour : la limite de
  Gmail") and, while copying, the day it should end; the words come from
  the catalogue, French and English.
- The writer folds a message's text once, for the index and for
  set-apart's rules.
- The extractor stays a separate process (`hocus-owl-extract`, kept
  apart from the daemon on purpose: docs/dev/reference.md, "Attachments'
  text") but serves attachments in turn while the copy runs, ended when idle.

### 2.4 Numbers to reach

On the bench, window closed: the 8,000-message copy **under 20 s**
(from 28.7 s); window open: within 5 % of that (section 1.4). On the
Gmail test account: the bytes a second of each phase reported in the
ticket, and compared with the budget's pace. The acceptance adds a
re-import of an account by the maintainer, noting what feels slow; #128
closes on that, not on #179 alone.

### 2.5 Tests

`owl-sync`'s `copy_speed` (on purpose) gains the 8,000-message corpus
with attachments and prints the phases' times; a `owl-daemon` test checks
the panel's words for the days; the extractor's tests check one process
serves several attachments and ends when idle.

## 3. An empty inbox shows a drawing (#159)

### 3.1 What he sees

With no conversation in the inbox, the list's place holds a drawing,
large (up to 300 px wide, never wider than the column less 24 px),
centred: the owl asleep on its branch under a moon. No words. The
reading pane beside it is its paper, plain. The mockup's S45 shows it in
both themes and with reduced motion (its other two drawings stay there
for the record).

### 3.2 Rules

- Drawn as the mark is drawn: filled shapes, a dark outline, the amber
  of the eyes, the body in the theme's own two greys; light and dark
  themes each have their colours (the mockup's `--e11-*`).
- An SVG in the kit (`ui::icon`'s path), its sizes whole pixels (#153);
  under 280 px of column it scales down whole, never cropped.
- The inbox only: Plus tard, Brouillons and a search without results
  keep their one line.
- Shown only when the inbox list is empty and loaded (never during the
  first read, never during a copy's headers phase: then the list says it
  is being filled, as today).
- The screen reader: an image named "Boîte vide" / "Inbox empty"
  (catalogue).
- Motion: when the inbox empties while the window shows it, 2 s (the
  owl settles, the z's rise once), then still: no frame asked after.
  With reduced motion, or when the window opens on an empty inbox, still
  from the start.

### 3.3 Tests

`shots::` of the empty inbox, both themes and languages, at 1,280 px and
at the narrowest window; an AccessKit test hears the name; a test that
the list with one conversation shows no drawing.

## 4. Double and triple click in the reader (#201)

### 4.1 What he sees

In the reader, as in a browser: a double click selects the word under
the pointer; a triple click the paragraph (a block: a paragraph, a list
item, a table cell). The selection is
in the account's colour (the mockup's S46). A drag after a double click
extends word by word; after a triple click, paragraph by paragraph.
Shift+click extends what is selected.

### 4.2 Rules

- A word: Unicode word boundaries (UAX #29), so "l'atelier", "e-mail"
  and an address behave as in Firefox; punctuation alone is not a word.
- The clicks count by the desktop's double-click time and distance
  (as #198's drag does), not a fixed 500 ms.
- The primary selection gets the text at once (a middle click pastes it
  elsewhere); the clipboard only at Ctrl+C (#198's rule).
- In a folded message's line, a double click opens it (today's single
  click), never selects.
- Blitz draws the page (decision 0003): the selection is the reader's,
  in owl-reader, as #198 built the drag.

### 4.3 Tests

owl-reader's tests: a double click on a word, on punctuation, on an
address; a triple click in a paragraph, a list item, a table cell; the
primary selection's text; a drag after a double click.

## 5. A long conversation opens on the mail to read (#202)

### 5.1 What he sees

He opens a conversation of nine mails, two of them unread: the read ones
are folded, and the page is already at the top of the first unread
mail, just under the reader's head, its edge marked in the account's
colour (the mockup's S47). The folded ones are above, a scroll away.

### 5.2 Rules

- The mail to read: the one a notification or a search
  hit named; else the oldest unread; else the last.
- The page opens there: the first frame drawn is already at that
  place; no animated scroll, so nothing for reduced motion to change.
- When the rest of the conversation is shorter than the pane, the page
  goes as far as it can, with no blank added below.
- Once he scrolled, clicked or typed in the page, nothing moves it: a
  reply that arrives is added at the bottom; a mail unfolded by hand
  opens in place, the mail above it staying where it was (the scroll
  compensates for what opened above the view).
- A remote image loading later, a font, an attachment's card: the mail
  to read keeps its place until he scrolls (the scroll compensates while
  the page settles, at most 2 s).

### 5.3 Tests

`owl-window`'s `reader::`: a seeded nine-mail conversation, two unread,
opens with the third-from-last mail's top at the page's top; from a
notification, on its mail; all read, on the last; a reply arriving after
a scroll leaves the offset unchanged; shots, both themes.

## 6. The quoted history in a mail folds (#203)

### 6.1 What he sees

In a conversation, a reply he received shows its own few lines and its
signature; under them, the earlier messages it quotes are one line: a
chevron, "Historique : 3 messages, depuis Alex Martin, lun. 23 nov.",
and nothing else (the mockup's S48). A press on the line unfolds the
history in place, as the mail sent it (its attribution lines, nested
quotes, the old signatures); another press folds it. Every mail of a
long conversation is now as long as what it says.

### 6.2 What is quoted history

Found in the reader process (owl-reader), on the sanitized document,
before it is drawn (CONT-10: no re-parse after sanitizing; the fold is a
node of the same tree):

- **HTML**, the containers CONT-33 lists, outermost first:
  - Gmail: `div.gmail_quote` (its `div.gmail_attr` attribution and
    `blockquote.gmail_quote`), and `div.gmail_quote_container`;
  - Outlook: `div#divRplyFwdMsg` and everything after it in its
    parent; the "De : / Envoyé : / À : / Objet :" (From/Sent/To/Subject)
    header block with a top border (`border-top:solid #E1E1E1`) and what
    follows;
  - Apple Mail and Thunderbird: `blockquote[type=cite]`, with the
    `div.moz-cite-prefix` or the "Le … a écrit :" line before it;
  - Yahoo: `div.yahoo_quoted`;
  - a plain `blockquote` that is the last block of the body (after the
    new text and its signature) and follows an attribution line.
- **Attribution lines**, French and English, as text or HTML: "Le
  <date>, <nom> a écrit :", "Le <date> à <heure>, <nom> <adresse> a écrit
  :", "On <date>, <name> wrote:", "<name> wrote:", with the date in any
  of the forms Gmail, Outlook and Apple write; the line folds with the
  quote it introduces, never alone.
- **Plain text**: from an attribution line followed by `>` lines to the
  end, or a run of `>` lines that reaches the end of the text (only
  trailing blank lines and a signature may follow); the quote depths
  stay nested bars inside the fold (CONT-40).
- **Not history**:
  - a quote in the middle of the new text (an answer between quoted
    lines, bottom-posting): it stays, unfolded; only a trailing quote
    folds;
  - a **forwarded mail** ("---------- Message transféré ---------",
    "Forwarded message", Outlook's forward block, a `message/rfc822`
    part): kept whole; it is the content;
  - the mail's own signature (after `-- `, `div.gmail_signature`,
    Outlook's signature block) when it comes before the quote: it stays
    visible.
- When nothing would be left visible (a mail that is only a quote), it
  does not fold.

### 6.3 Rules

- Folded by default in every mail of a conversation, the last one
  included; a press (or Enter/Space on the focused line) unfolds; the
  state lasts while the conversation is open, not stored.
- The line: "Historique : N messages, depuis <nom>, <jour>" / "History: N
  messages, from <name>, <day>" (N the attribution lines found, 1 when
  none can be counted: "Historique cité"), the words from the catalogue,
  French and English, in the window's look (a chevron in the account's
  colour, the reader's paper).
- A search hit inside the history unfolds it (the hit is shown, #202's
  rule: the page opens on it).
- Selection (#201) and a drag never cross into a folded history; Ctrl+A
  selects what is visible.
- The window's "Répondre" still quotes the whole mail, history included,
  as Gmail does (writing.md section 2: the composer's own fold).
- Screen reader: the line is a button, "Historique, 3 messages, replié"
  with its expanded state; unfolded, the history follows it in the
  reading order.
- Remote images inside a folded history are not loaded even when the
  mail's images are shown, until it unfolds (fewer requests).

### 6.4 Tests

Invented fixtures in `crates/owl-bench/fixtures/` (a folder `quotes/`
with its `SOURCE`), addresses in `example.com`: a Gmail reply with
nested `gmail_quote`; an Outlook reply with `divRplyFwdMsg` and the
French header block; an Apple Mail `blockquote type=cite`; a plain-text
reply in French with `>` lines and a `-- ` signature before them; a
bottom-posted reply (nothing folds but the trailing part); a forward
(nothing folds); a mail that is only a quote (nothing folds). owl-reader:
each fixture's visible text and fold count; the fold is in the sanitized
tree (no re-parse); the line's words in both languages. owl-window
`reader::`: folded by default, a press unfolds, Enter on the focused
line, the AccessKit name and state; shots of S48, both themes.

## 7. The owl at small sizes (#82)

**To choose among T1 to T4.** Three rounds were turned down on
2026-12-04: D1 to D3 ("an angry little man", "as much a cat as an
owl"), E1 to E6 (round cartoon eyes: "nothing pleases me"), then F1 to
F5 and G1 to G3 (flat orange facets in GitLab's manner, square eyes).
For the fourth, the maintainer pointed to a stock line-art sheet (an
owl's head, a feather, a bird's foot, black outlines on white) for its
language only, and to the owl's talons as the mark, seeded with
"talons holding an envelope". Nothing is traced or copied from that
sheet or from any existing logo: the drawings are ours.

### 7.1 What he sees

The owl's page (the mockup's S49, "La chouette, en petit", in the s11
view) shows the four. Each at 16, 22, 24 and 32 px on a dark bar, a
light one and a coloured one, without a dot and with the blue (new),
red (important) and amber (to reconnect) dots; 16 and 22 px at 4x,
pixel by pixel, on the three bars; the large one at 96 (on the three
bars) and 256, then the 24 px drawing enlarged; then in the window's
head, a notification and the launcher. The s11 view wears the
recommended one until one is chosen; "L'essayer partout" puts another
in the whole mockup.

All are line art: one clean stroke of even weight, the inside left
open so the bar shows through; dark lines (`#1B1E26`) on a light bar,
light lines (`#F6F3EC`) on a dark or coloured one. The foot is an
owl's: two toes forward and two back (zygodactyl), short scaled toes,
big curved talons drawn solid, a feathered leg ending in a cuff of
feather points over the toes. Where the foot passes in front of the
envelope, the envelope's line stops short of it, as in an engraving.

- **T1, the catch**: from the side, as a bird of prey carries its
  catch: the leg comes down from the left, one toe in front of the
  envelope's top edge and one behind, their talons closing on it; from
  32 px the second front toe.
- **T2, the arrival**: two feet hold the envelope by its top edge, one
  on each side, as if the owl flew it in; each foot a toe in front and
  one behind, two talons.
- **T3, the corner**: the fewest lines: the envelope, and on its top
  right corner three talons closing (one on the top, one on the side,
  one at the corner) under a short leg.
- **T4, the foot-flap** (own idea): the envelope's open flap is the
  foot: the leg comes down to its peak, the flap's two edges are two
  toes whose talons hook the envelope's two top corners, the middle toe
  rests its talon on the edge. Foot and envelope share
  their lines.

How each reads at 16 px, honestly: none shows talons at 16 px; the
foot becomes a few pixels on top of an envelope. T3 reads as an
envelope with a small hook at its corner; T4 as an envelope with a
peaked flap (could pass for "into the envelope"); T1 as a pot with a
handle; T2 as an envelope with two bumps. From 22 px the talons start
to show in T3 and T4; from 32 px all four read as a foot holding mail.

**Recommended: T4**, the strongest from 32 px (a raptor's foot gripping
the envelope, one symmetric figure, nothing stern) and the cleanest
silhouette at 16 px, where it stays an envelope and never becomes
something else. Runner-up: T3, the fewest lines.

### 7.2 Rules

- One mark everywhere: the tray (with the dot, daily-use.md section 7),
  the window's head strip, the notifications' icon, the launcher's icon
  (`packaging/icons`, every size of hicolor).
- **Small first.** Each T is drawn in 16 units: stroke 1.5 px at 16 px
  and 2 px at 22 and 24, a toe a single line. From 32 px the same
  drawing gains the leg's feathers, the toes as outlined tubes with
  their scales, and the hidden toe or talon; the large sizes (48 to
  256) are the 32 drawing with a thinner stroke (1.1 px on the 32 grid
  at 96, 0.8 at 256), never the 16 enlarged.
- **The language**: line art, one even stroke, round caps and joins;
  only the talons are solid. No fill but the talons, no colour but the
  ink.
- **Two inks**: dark lines on a light bar, light lines on a dark or
  coloured one; the tray follows the desktop's theme (light or dark
  panel), the head strip and the launcher's tile take the light lines.
  Sent as pixmaps, as today's tray.
- **The dot** keeps its three colours, in the corner the foot leaves
  free (top right for T1, bottom right for T2 to T4: it may cut the
  envelope's corner, never a talon), cut out of the mark with a clear
  ring (1 px at 16); 5 px across at 16, 7 at 22, 8 at 24, 10 at 32.
- Done when (the issue's): the maintainer recognises it at 16 px on his
  own bar, light and dark.

### 7.3 Tests

owl-daemon `tray::pixmap` (on purpose) writes the new pixmaps, one per
size and per ink from its own drawing; the package's icons rebuilt from
the 32 drawing; `shots::` of the head strip.

## 8. The Linux-only crates under a target cfg (#204)

From the macOS study (docs/spikes/14-macos.md, #200): no behaviour
change on Linux, a door kept open. The Linux-only dependencies (zbus and
the D-Bus services, the Wayland listeners, the reader's `unshare`
sandbox, the tray, GNOME's accounts…) move under
`[target.'cfg(target_os = "linux")'.dependencies]` and their code under
`cfg(target_os = "linux")`; shortcuts use the platform's command key
where the study says. No macOS build in CI; `cargo check --target
aarch64-apple-darwin` may still fail, and what fails is listed in the
study. Tests: the full suite unchanged on Linux; `cargo deny` and
`cargo machete` pass.

## 9. Mockup

`mockups/index.html`, the "Au Sprint 11" view (`#v=s11`, or a scenario
`#s=45` to `#s=49`): S45 to S48 in the window, S49 opens the owl's page.
Screenshots of each, for this review, were taken headless (Chrome) and
are not committed.
