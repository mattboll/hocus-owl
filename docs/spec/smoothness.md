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
    holding an envelope, in line art), turned down too; then decided:
    the maintainer's own owl, vectorised, simplified below 48 px.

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
| S49 (new) | "La chouette, en petit": the maintainer's owl, vectorised, each small size (16 to 32 px) drawn on its own grid, on dark, light and coloured bars, with each dot, 16 and 22 px at 4x, the large one at 96 and 256 (#82) |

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
  at most once a second while its copy is in the `Headers` phase (the
  rows it lists, 300 a second: decided 2026-12-04), and, while it is in
  the `Recent` or `Rest` phase, at most once a second when only
  `content` moved; at once otherwise. A paced `changed` goes with the
  once-a-second `sync` event (2 s at most when none comes), so the window
  draws once for both. None is lost: the last `seq` of the second is
  sent.
- **Said what changed**: `changed` carries what kinds moved since the
  last one: `rows` (a message added, removed, or moved between lists),
  `flags` (read, important, labels), `content` (bodies, attachments'
  texts, index entries only). The window reads: `rows` and `flags`, the
  counts, the list, the open conversation and a search; `content` alone,
  the open conversation if one of its messages became whole, the list
  while one of the rows it shows is still here by its headers only (else
  it would say "pas encore copié" until the next `rows`: decided
  2026-12-04), and a search in progress; nothing else. An old window
  that ignores the field reads everything, as today (the link's version
  says which).
- **A new mail and a gesture show at once**: a message that arrives by
  IDLE, a gesture's result, an undo (and a draft, the outbox) never wait
  for the pace, whatever the phase: the daemon tells them apart from
  what the copy stores.
- **No frames for a copy**: no spinner (decided); the sidebar shows the copy's
  figure, updated with the once-a-second `sync` event; no spinner while
  `Copying`. Arrivals in the list animate only rows that enter the
  visible page, and none while the copy lists headers: the rows it
  brings, a new mail among them, appear still.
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

**Decided (2026-12-04): the maintainer's owl, vectorised, simplified
below 48 px.** Four rounds of ours were turned down (D1 to D3, E1 to
E6, F1 to F5 and G1 to G3, then T1 to T4, talons holding an envelope
in line art). The maintainer then chose his own picture of an owl, a
1254 px raster: a flat owl, brown head with two swept ear-tuft brows,
cream facial discs, amber-ringed dark eyes with a white highlight, an
orange diamond beak, a cream chest with three tan marks and two
dark-brown wings, on a navy rounded tile. It is redrawn as is, not
redesigned; the raster itself is not in the repository.

### 7.1 What he sees

- `mockups/icons/owl.svg`: the same owl, as clean SVG, hand-written
  paths measured from the raster (same proportions, shapes and colours,
  sampled from it), mirrored about the owl's axis. The raster's
  defects are gone: the dark smudges inside the tile (holes in its
  alpha), the black corners (transparent outside the rounded tile), the
  soft edges. Rendered at 1254 px over the original, its edges lie
  within a few pixels of the raster's; what remains is the raster's
  faint shading inside the flat areas.
- Four small sizes, each drawn on its own pixel grid (edges on whole or
  half pixels), the same owl simplified:
  - `owl-32.svg`, `owl-24.svg`, `owl-22.svg`: the tile, the head, the
    two brows, the big eyes (cream disc, amber ring, dark pupil, the
    highlight as a pixel or two), the beak, the cream chest and the two
    wings in their two browns (dark, and the lighter crescent on the
    inner side). Dropped: the small lower ear tufts and the chest's
    three marks. From 24 px down the eyes grow (disc 9 px, ring 1 px,
    pupil 3 px) so they stay the face.
  - `owl-16.svg`: the head filling the tile, the brows, the eyes (disc,
    amber ring, 3 px pupil, no highlight), the beak. No chest, no wings.
- The status dot (daily-use.md section 7: blue new, red important,
  amber to reconnect) in the bottom-right corner of each small size,
  on the wing and the tile's corner, never on the eyes, cut out with a
  clear ring: `owl-N-new.svg`, `owl-N-important.svg`,
  `owl-N-reconnect.svg`. 5 px across at 16, 7 at 22, 8 at 24, 10 at 32;
  the ring 1 px at 16, 1.5 at 22 and 24, 2 at 32; colours as the
  mockup's `DOTS`.
- The owl's page (the mockup's S49, "La chouette, en petit", in the s11
  view): each size at 1x on a dark, a light and a coloured bar, without
  a dot and with each; 16 and 22 px at 4x, pixel by pixel; the large one
  at 96 and 256; then the window's head, a notification and the
  launcher. The s11 view wears it everywhere.

### 7.2 Rules

- One owl everywhere: the tray (with the dot), the window's head strip,
  the notifications' icon, the launcher's icon (`packaging/icons`,
  every size of hicolor).
- 48 px and up: `owl.svg` itself, scaled. Below: the size's own
  drawing; a size between two (the tray at 20, a notification's badge)
  takes the nearest drawing, scaled, never the big one reduced.
- Full colour on every bar (the tile carries its own navy): no second
  ink, no theme switch.
- The dot keeps its three colours, bottom right, as above.
- Done when (the issue's): the maintainer recognises it at 16 px on his
  own bar, light and dark.

### 7.3 Tests

owl-daemon `tray::pixmap` (on purpose) writes the tray's pixmaps from
these SVGs, one per size and per dot, and the package's icons
(`packaging/icons/hicolor`, the scalable one `owl.svg`); `shots::` of
the head strip.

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
