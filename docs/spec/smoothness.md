# Sprint 11: smoothness and polish

Status: **proposed**, for the maintainer's approval, with the mockup's
"Au Sprint 11" view (scenarios S45 to S49, and the owl's page). Tickets:
[sprint-11-tickets.md](sprint-11-tickets.md). Built on
[copy](copy.md) (sections 6 and 10: the first copy, its budget, what the
background process reports), [window-reading](window-reading.md) (the
list, the reader, its folds), [writing](writing.md) (section 2: the
quote under a reply; section 4: drafts on the server), [daily-use](daily-use.md)
(section 7: the dot) and [opening](opening.md) (section 6: motion,
reduced motion). Pitfalls SYNC-50, SYNC-51, SYNC-52, CONT-33, CONT-40.
Needs §3 (no AI; the server is the truth), §6.

## Open questions

The spec cannot settle these alone. Each has a recommendation; the
mockup shows the recommended answer unless it says otherwise.

1. **#179, the window's budget during a copy.** (a) pace `changed`
   only; (b) pace it and say what kind of change it was, so the window
   reads only what can have changed; (c) as (b), and the sidebar's
   counts kept by the writer instead of counted. **Recommended: (b)**,
   with the target "under 5 % of a core on average, at most 2 store reads
   a second" (section 1.4); (c) only if `places` still costs more than
   50 ms on a 100,000-message store once (b) is in.
2. **#179, the sidebar's spinner while a copy runs** asks the window
   for a frame at every refresh for the whole copy (section 1.2). (a) a
   spinner that turns at 10 frames a second; (b) no spinner: the copy's
   figure ("1 240 / 8 000") changes once a second and nothing turns.
   **Recommended: (b)**: a copy lasts days on a real account (the
   budget), and a figure says more than a wheel.
3. **#128, where to time a real copy.** The bench says what the code
   costs; only Gmail says what Gmail gives. (a) the #128 agent times a
   copy of the Gmail test account (read-only, as every copy is) and
   reports bytes a second per phase; (b) the bench only. **Recommended:
   (a)**, following CLAUDE.md (the test account first, never a real one).
4. **#128, what "slow" was.** (a) the inbox took long to fill; (b) the
   whole copy takes days; (c) the window was sluggish meanwhile.
   Measured: (a) is 2 s for 8,000 messages on the bench; (b) is the 2 GB
   budget, by design (Gmail allows 2.5 GB a day, SYNC-50); (c) is #179.
   **Recommended: the targets of section 2.4**, and #128 closes with
   #179's fix and the copy panel telling the budget's day count up front
   (section 2.3).
5. **#159, which drawing.** (a) the owl asleep on its branch, under the
   moon; (b) the owl watching two pandas at play; (c) the owl on the
   mailbox, one eye open. **Recommended: (a)**: "nothing waits" read at
   a glance, and the owl is the mark's.
6. **#159, where it shows.** (a) the inbox only; (b) every empty list,
   each its own drawing; (c) every empty list, the same drawing.
   **Recommended: (a)**: the empty inbox is the moment to mark; Plus tard,
   Brouillons and a search without results keep their one line, which
   says what to do (a search's line helps find).
7. **#159, motion.** The mockup moves it a little (the z's rise, the
   owl breathes). A loop asks frames for as long as the inbox is empty:
   the cost #179 removes. (a) still; (b) a 2 s motion when the inbox
   empties, then still; (c) the loop. **Recommended: (a)**. No words
   under it (the maintainer's rule); a screen reader hears "Boîte vide" /
   "Inbox empty"; the reading pane beside it is its plain paper, without
   the keys' hint.
8. **#201, a triple click** selects (a) the paragraph (a block: a
   paragraph, a list item, a table cell), as browsers and Gmail do, or
   (b) the line as drawn. **Recommended: (a)**.
9. **#202, "the mail to read".** (a) opened from a notification or a
   search hit: that mail; else the oldest unread mail; else the last
   mail; (b) always the last. **Recommended: (a)**. The page opens there
   directly (no scroll seen, so nothing for reduced motion to stop); once
   he scrolled, a reply arriving or a mail unfolded by hand never moves
   the page.
10. **#203, what he saw.** Today the quote is already folded by default
    (writing.md section 2, `quote_open: false`), one line which a press
    unfolds; unfolded, it holds the whole earlier conversation as the
    answered mail quoted it. Was it (a) the unfolded quote, long; (b) a
    draft reopened from Gmail or the phone, whose quote sits inside the
    text where nothing folds it; (c) something else? **To confirm with a
    screenshot**; the spec covers (a) and (b).
11. **#203, folded by default, and leaving it out.** (a) folded by
    default (as today), the line folds and unfolds, and a ✕ on it leaves
    the quote out of the mail sent ("La remettre" puts it back); (b)
    folding only, always sent, as Gmail does. **Recommended: (a)**: our
    quote is not in the editor (writing.md section 2), so there is no
    other way not to send it. A forward has no ✕: what is forwarded is
    the mail.
12. **#82, which mark.** D1 the token (an amber disc that is the head),
    D2 the filled silhouette with a light rim, D3 the symbolic mark in
    the bar's own colour, or none (keep #66). **Recommended: D1**: it
    brings its own background, so it reads the same on a dark, light or
    coloured bar, and keeps the dot's three colours. D3 reads perfectly
    on any bar but the desktop paints the whole icon, dot included: the
    dot would say "new" and no longer "important" or "to reconnect"
    (daily-use.md section 7).

## In one page

Sprint 11 makes what is there feel finished. Two tickets come from
measuring (#179, #128), four from using it every day (#159, #201, #202,
#203), and one is the mark (#82).

| Scenario | What this sprint gives it |
|---|---|
| S1, S2 (the copy) | The window stays near idle while an account copies; the copy says how many days the budget makes it last (#179, #128) |
| S45 (new) | "Rien n'attend": an empty inbox shows the owl asleep, no words (#159) |
| S46 (new) | "Un mot, une ligne": double click a word, triple click a paragraph, in the reader (#201) |
| S47 (new) | "Ouvrir sur le mail à lire": a long conversation opens on the top of the first unread mail (#202) |
| S48 (new) | "La citation, repliée ou retirée": the quote under a reply folds, unfolds, or stays out of the mail (#203) |
| S49 (new) | "La chouette, en petit": three filled marks at 16 to 32 px on dark and light bars (#82) |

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
- **No frames for a copy**: per question 2, the sidebar shows the copy's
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
  test account can measure (question 3).
- **Not**: the window taking 14 % of the writer's CPU (#179); folding
  the same text twice (the index's fold and set-apart's), which the
  writer could do once per message; one process per attachment where a
  long-lived extractor would serve them in turn.
- What the maintainer most likely felt on 2026-11-24 (release of sprint/7):
  the window sluggish and hot during the copy (#179, found later on his
  work account), and a copy whose end is days away without the panel
  saying so up front.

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
Gmail test account (question 3): the bytes a second of each phase
reported in the ticket, and compared with the budget's pace.

### 2.5 Tests

`owl-sync`'s `copy_speed` (on purpose) gains the 8,000-message corpus
with attachments and prints the phases' times; a `owl-daemon` test checks
the panel's words for the days; the extractor's tests check one process
serves several attachments and ends when idle.

## 3. An empty inbox shows a drawing (#159)

### 3.1 What he sees

With no conversation in the inbox, the list's place holds a drawing,
large (up to 300 px wide, never wider than the column less 24 px),
centred: per question 5, the owl asleep on its branch under a moon. No
words. The reading pane beside it is its paper, plain. The mockup's S45
shows the three drawings, both themes, reduced motion.

### 3.2 Rules

- Drawn as the mark is drawn: filled shapes, a dark outline, the amber
  of the eyes, the body in the theme's own two greys; light and dark
  themes each have their colours (the mockup's `--e11-*`).
- An SVG in the kit (`ui::icon`'s path), its sizes whole pixels (#153);
  under 280 px of column it scales down whole, never cropped.
- Shown only when the inbox list is empty and loaded (never during the
  first read, never during a copy's headers phase: then the list says it
  is being filled, as today).
- The screen reader: an image named "Boîte vide" / "Inbox empty"
  (catalogue).
- Motion per question 7: still.

### 3.3 Tests

`shots::` of the empty inbox, both themes and languages, at 1,280 px and
at the narrowest window; an AccessKit test hears the name; a test that
the list with one conversation shows no drawing.

## 4. Double and triple click in the reader (#201)

### 4.1 What he sees

In the reader, as in a browser: a double click selects the word under
the pointer; a triple click the paragraph (question 8). The selection is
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

- The mail to read, per question 9: the one a notification or a search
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

## 6. The quote under a reply can be hidden (#203)

### 6.1 What he sees

Under his reply, the answered mail is one bold line: a chevron, who
wrote, when, how many lines, and a ✕ (the mockup's S48). A press on the
line unfolds the quote, read only; another folds it. ✕ leaves it out of
the mail: the line says "La citation de Gérard Lenoir ne partira pas",
struck, with "La remettre".

### 6.2 Rules

- Folded by default (today's), per question 11.
- Folding changes nothing in the mail sent; ✕ removes the quote from
  the mail sent (text and HTML parts, the attribution line included);
  the threading headers stay (writing.md section 5: the reply stays in
  its conversation).
- A forward: its block folds the same way, without ✕.
- A draft keeps the state: in the local draft's record (`quote: folded |
  open | left_out`), and on Gmail as the mail would be sent (left out: no
  quote in the server's draft; reopened from the server, a draft with no
  quote has none). A draft opened from Gmail or the phone whose quote is
  inside its text (question 10 (b)): the `div.gmail_quote` block is
  taken out of the editor into the same folded line at reopening, never
  lost (CONT-33).
- Keys: the line is a button (Enter or Space folds and unfolds); ✕ by
  Shift+Delete when the line has the focus. Words from the catalogue:
  "Ne pas citer" / "Don't quote", "La remettre" / "Put it back", "N
  lignes" / "N lines".
- Screen reader: the line a button "Citation de Gérard Lenoir, 36
  lignes, repliée" (expanded state), ✕ a button "Ne pas citer".

### 6.3 Tests

owl-compose: a reply left out has no quote and keeps `In-Reply-To` and
`References`; a forward refuses left out. owl-window `composer::`: the
three states, the draft reopened in each; shots. owl-sync's sender: the
draft on the bench's Gmail layer with and without the quote.

## 7. The owl at small sizes (#82)

### 7.1 What he sees

The owl's page (the mockup's S49, "La chouette, en petit", in the
s11 view) shows today's mark and three new ones, filled, never in
strokes: each at 16, 22, 24 and 32 px on a dark bar and a light one,
with the blue, red and amber dots at 16 and 24, then 16 px pixel by
pixel, then in the window's head, a notification and the launcher.
"L'essayer partout" puts it in the whole mockup.

### 7.2 Rules

- One mark everywhere: the tray (with the dot, daily-use.md section 7),
  the window's head strip, the notifications' icon, the launcher's icon
  (`packaging/icons`, every size of hicolor).
- Drawn on the 24 grid for 16 px: no detail under 1.5 units (1 px at
  16), shapes filled.
- D1 and D2 are pixmaps, as today's tray sends; D3 would be an icon
  name (`hocus-owl-symbolic`) in the package's icon theme, which the
  desktop recolours whole (question 12).
- Done when (the issue's): the maintainer recognises it at 16 px on his
  own bar, light and dark.

### 7.3 Tests

owl-daemon `tray::pixmap` (on purpose) writes the new pixmaps; the
package's icons rebuilt from the one SVG; `shots::` of the head strip.

## 8. Mockup

`mockups/index.html`, the "Au Sprint 11" view (`#v=s11`, or a scenario
`#s=45` to `#s=49`): S45 to S48 in the window, S49 opens the owl's page.
Screenshots of each, for this review, were taken headless (Chrome) and
are not committed.
