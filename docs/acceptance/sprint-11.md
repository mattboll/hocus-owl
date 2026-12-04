# Sprint 11 acceptance: smoothness and polish

On your machine, in your session (smoothness.md). The Gmail test
account, `Essai`; your real account only to read. The words quoted are
the catalogue's English; the window shows them in your language.

This sprint brings: your owl, at every size (#82); the owl asleep in an
empty inbox (#159); a window near idle while an account is copied
(#179); a faster first copy, and the days it lasts (#128); double and
triple click in the reader (#201); a long conversation opening on the
mail to read (#202); the quoted history folded in each mail (#203); the
Linux-only crates under a target cfg (#204); a test made sturdy (#205).

## 0. What was checked without you

Each section of the spec has its tests on the bench. Measured:

- #179, the bench's 8,000-mail copy, the window open on the inbox: 4.5 %
  of a core on average over the copy (19.5 % before).
- #128, the same copy: 18.5 s with the window open (24.6 s before). On
  `Essai` (read-only copy): 298 KB/s over the whole copy, about 13 times
  the pace of Gmail's 2 GB a day; on a real-sized account the budget,
  not the code, sets the days.
- #204: the full suite, `cargo deny`, `cargo machete` and clippy pass on
  Linux.

## 1. Install the package

As in Sprint 10: the package I build (`packaging/deb/build.sh`), then
`sudo dpkg -i` yourself ([package.md](package.md), section 3).

Expected: `hocus-owl status` says the new version.

## 2. The owl at small sizes (#82)

1. Your bar, light theme: the tray's owl at 16 px. Expected: you
   recognise your owl (the head, the brows, the amber eyes, the beak).
2. The same in the dark theme.
3. A new mail on `Essai`: the blue dot, bottom right, never on the eyes.
   An important one: the red dot.
4. The launcher (GNOME's applications grid, the dock), a notification's
   icon, the window's head strip: the same owl.

## 3. The empty inbox (#159)

1. On `Essai`, archive the inbox's conversations one by one. Expected:
   when the last goes, the owl asleep on its branch under the moon,
   centred, no words; it settles and the z's rise once (2 s), then
   nothing moves.
2. "Undo" brings them back; the drawing goes.
3. Close and reopen the window on an empty inbox: the drawing, still
   from the start. The same with reduced animation asked in GNOME's
   settings (Accessibility).
4. Later, Drafts, a search with no result: their one line, no drawing.

## 4. Re-importing an account (#128)

1. Remove `Essai`: its settings, "Remove…", "Erase it from this
   computer". Expected: "No mail is deleted on the server."
2. Add it again. "Before copying Essai" says how long the copy lasts,
   with the budget a day.
3. Let it copy. The copy panel says the time left; `Essai` copies in
   under a day, so no end day. On an account over a day's budget (2 GB),
   "Before copying" says the days ("…, 2 GB a day: Gmail's limit") and
   the panel the day it should end ("done around …").
4. Note here what feels slow, and where (headers, the last 30 days, the
   rest, opening a mail during the copy). #128 closes on your notes.

## 5. The window near idle during a copy (#179)

During the copy of section 4, the window open on the inbox:

1. In a terminal: `top -p $(pidof hocus-owl-window)`. Expected: the
   window's %CPU mostly under 5, a short rise while the headers come.
2. Nothing turns in the sidebar; the copy's figure changes once a
   second; the rows the copy lists arrive still.
3. Close the window to the tray: `hocus-owl-window` under 1 %, or gone.
4. Write to `Essai` from your phone during the copy: the mail shows in
   the list within a second or two of arriving.

## 6. Double and triple click in the reader (#201)

In a mail of your choice:

1. Double click a word: it is selected, in the account's colour. Try
   "l'atelier", "e-mail", an address.
2. Triple click: the paragraph (or the list item, the table cell).
3. Double click, then drag: the selection grows word by word. Triple
   click, then drag: paragraph by paragraph.
4. Shift+click further: the selection extends to there.
5. Middle click in another program: the selected text is pasted.
   Ctrl+C puts it in the clipboard.
6. Double click a folded mail's line: it opens, nothing is selected.

## 7. A long conversation opens on the mail to read (#202)

1. A conversation of many mails with some unread: it opens on the top
   of the first unread, its edge in the account's colour; the read ones
   folded above, a scroll away. No animated scroll.
2. All read: it opens on the last mail.
3. A notification of a new mail in a long conversation, pressed: the
   conversation opens on that mail.
4. A search hit in an older mail: the conversation opens on it.
5. Scroll a little, then wait while images load: nothing moves the page
   under you.

## 8. The quoted history folds (#203)

1. A reply that quotes earlier mails (from Gmail, Outlook, Apple Mail,
   a plain-text one with `>`): its own words and signature, then one
   line "History: N messages, from <name>, <day>".
2. Press the line (or Enter on it): the history opens in place, as the
   mail sent it; press again: it folds.
3. A forwarded mail: whole, no fold.
4. Search a word found only in a quoted history: the hit's mail opens
   with its history unfolded.
5. "Reply" to such a mail: the composer quotes the whole mail, history
   included.

## 9. The Linux-only crates (#204), the upgrade test (#205)

Nothing to do: #204 changes nothing on Linux, and this whole acceptance
is its check; #205 made a test sturdy (the drain cuts read-only steps).

## 10. Left to your judgement

- A double click splits an address at its dots (UAX #29, as Firefox).
- A triple click selects the block (paragraph, list item, cell), not
  the visual line.
- The unread mails above the named one (notification, search hit) are
  unfolded too.
- The history's day is the day as its sender wrote it, not converted to
  your time zone.
- The tray's dot at 48 px.
- The z's of the empty inbox: 1.5 s each.

## 11. What is left

Note here what is wrong; each point becomes a ticket.
