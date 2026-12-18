# Sprint 12 acceptance: drafts and everyday gestures

On your machine, in your session (writing.md section 4, triage.md,
window-reading.md). The Gmail test account, `Essai`, for everything that
writes: the drafts and the Trash. The keys, the settings and the looks
on any account. The words quoted are the catalogue's English; the window
shows them in your language. The keys are said for your French keyboard.

This sprint brings: no more empty drafts, kept or sent to Gmail (#234,
#274); our draft and one written elsewhere in the same conversation
(#235); no stray copy of ours left in Gmail's Drafts (#236, #237, #272,
#273, #279); a window killed or a background process restarted under a
composer (#238); the conversation opened after a gesture left unread
(#242); the Trash in the sidebar and in the reader's bar (#240, #241,
#276); every key read as typed (#244, #280), keys for the places (#243)
and for the settings (#275); a gear on each account's row (#239), the
settings in three parts (#245), light or dark by the window's own choice
(#247); one name a gesture (#246).

The shots are in `~/github/hocus-owl-target-b/shots/` (239, 240, 241,
243, 247) and `~/github/hocus-owl-target/shots/` (245, 275), one folder
a ticket, light and dark.

## 0. What was checked without you

Each ticket has its tests on the bench (Dovecot, alone or behind the
Gmail layer; the window headless). No step by hand for these:

- #236: an upload whose answer was lost, then a send or "Delete": its
  copy is looked for and leaves Drafts for the Trash. `UID MOVE` only.
- #237: Gmail takes a draft and does not say its id: the version is
  found back by its Message-ID, nothing is appended twice, and its bytes
  count in the day's 300 MB.
- #272: the sender stopped right after it took the phone's version, then
  started again: nothing is appended, the phone's version is still the
  draft, ours is in the Trash once at most.
- #273: a plain server's Drafts deleted and made again, another client's
  draft at our version's number: that draft is never moved.
- #279: a message rewritten elsewhere under our Message-ID, with another
  size: neither taken for ours nor moved, at an upload and at a send.
- #241: the reader's bar needs 622 px in French; it wraps under a window
  of about 1256 px.
- #271: lettre 0.11.26, past its five advisories, and the four crates
  withdrawn from the registry replaced: `cargo deny check` passes again.
- #277, #281: two tests that failed by chance (the upgrade's count, a
  port freed then given to another test), fixed at the root.

Not run: the drafts tests on the Gmail test account (section 11).

## 1. Install the package

As in Sprint 11: the package I build (`packaging/deb/build.sh`), then
`sudo dpkg -i` yourself ([package.md](package.md), section 3). The
copies move to the new schema at their first opening.

Expected: `hocus-owl status` says the new version.

## 2. Drafts: empty ones, and one written elsewhere (#234, #274, #235)

On `Essai`, Gmail's page open beside it on its Drafts.

1. "New message", type nothing, close. The same with "Reply" on a mail.
   Expected: nothing in Drafts, here or on Gmail; no "draft in progress"
   on the conversation.
2. "New message": a subject and a line, then erase both, close. "Reply":
   type a word, erase it, close. "Reply": take one recipient off, close.
   Expected: no draft, each time.
3. "New message" to yourself, a line, close; wait until it is in
   Gmail's Drafts. Reopen it, erase everything, close. Expected: no
   draft here; on Gmail it left Drafts for the Trash.
4. "Reply" to a mail: add your other address in Cc, type no text, close;
   wait until it is in Gmail's Drafts. On your phone, start your own
   reply to the same mail and type a line. Expected: within a minute,
   Hocus Owl shows the phone's reply as the conversation's draft,
   without asking; Gmail's Drafts holds the phone's only, ours is in
   its Trash.
5. The same with a line typed in ours before closing. Expected: "This
   draft also changed elsewhere", the two texts side by side; nothing is
   uploaded or moved until you choose. Try "Keep this one", and "Keep
   the other version" on another.

## 3. A window killed, the background process restarted (#238)

1. "New message" to yourself, a line. In a terminal:
   `kill -9 $(pidof hocus-owl-window)`. Open the window again. Expected:
   the draft is in Drafts with your line (a second of typing lost at
   most), and in Gmail's Drafts within a minute.
2. The same with nothing typed. Expected: no draft left.
3. "New message", a line; `systemctl --user restart hocus-owl`; type a
   second line, close. Expected: the draft holds both lines.
4. "New message", nothing typed; restart the same way; then type a line
   and close. Expected: the draft holds your line.

## 4. The conversation opened after a gesture stays unread (#242)

On an inbox with a few unread conversations:

1. Open the first, press `e`. Expected: the next one opens by itself,
   and its row stays bold. Touch nothing: after 5 seconds it is read.
2. `e` again, then scroll or click in the mail at once. Expected: read
   at once.
3. `e` again, then go to another program's window for ten seconds.
   Expected: still unread when you come back; read within 5 seconds.
4. A run: `e` on several in a row, then at once click another
   conversation in the list. Expected: the one the last `e` opened, that
   you never read, is still bold.
5. "Unread" on a conversation opened that way: it stays unread while it
   is shown.

## 5. The Trash (#240, #241, #276)

Shots: `~/github/hocus-owl-target-b/shots/240` and `241`.

1. The sidebar: "Trash" before "Spam", no count beside it.
2. Open it. Expected: what you trashed, newest first. A row's hover,
   the reader's bar, the bar over checked rows: "Put back" and nothing
   that archives, marks, deletes or empties. `e`, `b` and `!` do
   nothing there.
3. "Put back" on one (or `#`): no sheet, the toast "Out of the trash"
   with "Undo"; the conversation is back where it was (the inbox, if it
   was there). `z` sends it back to the Trash.
4. Search `in:trash`: its results offer "Put back" alone too.
5. The inbox, a conversation open: the reader's bar says "Later",
   "Archive", "Unread", "Trash", "Spam", then "Not for agents". Press
   "Trash". Expected: no sheet; "“<subject>” moved to the trash" with
   "Undo"; the next conversation opens. "Undo" (or `z`) brings it back.
6. The same with `#`, nothing checked.
7. Check two rows, then "Trash" (or `#`): the sheet asks, with its
   count, as before.
8. The window 1280 px wide: the bar's six buttons on one line. Narrow
   it: "Not for agents" goes to a second line with its separator.
9. Send `Essai` a mail from your other address, trash it here, then
   from that address send a second mail in the same conversation (a
   reply to your own). Expected: the conversation is in the inbox,
   unread, with every gesture (not "Put back" alone); in "Trash" it is
   there too, with "Put back" alone.
10. "Trash" on it from the inbox, then "Undo". Expected: the reply
    alone went, and came back; the first mail never left the Trash.

## 6. The keys, on your real keyboard (#280, #244)

**No one has pressed these on a real keyboard.** Every key behind Shift
or AltGr did nothing, or was another key, in a real window, and the
tests could not see it. They now press as a French and a US keyboard
do, but no hand did. Press every line, on your French keyboard, on
`Essai` with a conversation open:

| Key | How you type it | Expected |
|---|---|---|
| `?` | Shift and `,` | the "Keyboard shortcuts" sheet; Escape closes it |
| `/` | Shift and `:` | the search field takes the keyboard |
| `⇧u` | Shift and `u` | the open conversation is unread (not back to the list, which is `u` alone) |
| `⇧i` | Shift and `i` | it is read again |
| `#` | AltGr and `"` | the open conversation goes to the Trash, no sheet; `z` brings it back |
| `!` | its own key | the open conversation is reported as spam; `z` undoes |
| Alt+1…9 | Alt and `&` `é` `"`…, no Shift | the first, second, third… account |
| `b`, then 1…4 | `&` `é` `"` `'`, no Shift | the "Later" picker's first to fourth choice |
| the same | Shift and those keys; the numeric keypad | the same choices |
| `j` `k` `e` | Caps Lock on | as with Caps Lock off |

Then the `?` sheet itself: every line of it does what it says when you
press it. Note here each key that does not.

## 7. Going to a place, the settings by a key (#243, #275)

Shots: `~/github/hocus-owl-target-b/shots/243`,
`~/github/hocus-owl-target/shots/275`.

1. `g` then `i`: Inbox. `g b`: Later. `g d`: Drafts. `g t`: Sent.
   `g a`: All mail. `g #`: Trash. `g !`: Spam. Expected: each does what
   pressing the place in the sidebar does, and `g #` trashes nothing.
2. `g`, wait three seconds, then `d`. Expected: nothing; you have 2
   seconds for the second key.
3. The `?` sheet: a group "Go to" with these seven, the groups in two
   columns; no key for "Outbox" nor for "Not for agents".
4. Ctrl and `,` from the list, then from a mail open. Expected: the open
   account's settings. In the `?` sheet, under "Reading", after
   Alt+1…9: "the open account's settings".
5. Ctrl and `,` with a sheet open: nothing more opens.

## 8. The gear, the settings in three parts (#239, #245)

Shots: `~/github/hocus-owl-target-b/shots/239`,
`~/github/hocus-owl-target/shots/245`.

1. The sidebar. Expected: a gear at the end of the open account's row,
   and of the row under the pointer; none on the others, whose address
   keeps its whole width. No "settings" line under the accounts.
2. Press the gear of an account that is not open. Expected: its
   settings, "<name>'s settings" on hover; the account shown behind has
   not changed.
3. The sheet. Expected: the connection at the top, then "The account",
   "Writing", "Agents", one shown at a time, the one shown in the
   account's colour; it opens on "The account".
4. Nothing lost. "The account": "Name", "Colour", "This account",
   "Remove…" (and on a plain server, where its mail goes). "Writing":
   "Your addresses", "Display name", "Signature". "Agents": what they
   read, what they do, what is not for them, the senders, the count.
5. Change the name, show "Writing", come back: what you typed is still
   there. Close: it is kept.

## 9. All accounts, and the appearance (#247)

Shots: `~/github/hocus-owl-target-b/shots/247`.

1. In the settings, each part in turn: "All accounts" and "Close" stay
   at the sheet's foot. "Agents" — "Cut them all off" is there, as
   before; "Plug them back" after it.
2. The window 800 px high, "Agents" shown: the part scrolls alone, the
   block stays.
3. "Appearance": "As the desktop", "Light", "Dark". With a mail open
   behind the sheet, press "Dark" on a light desktop. Expected: the
   window and the mail are dark at once. "Light" on a dark desktop: the
   reverse.
4. Close the window and open it again; `systemctl --user restart
   hocus-owl` and open it again. Expected: your choice is kept.
5. "As the desktop", then change the style in GNOME's settings
   (Appearance). Expected: the window follows, live; GNOME's default
   style gives light.

## 10. One name a gesture (#246)

1. A row's hover, the reader's bar, the bar over checked rows, a fold:
   "Archive", "Read", "Unread" (Ranger, Lu, Non lu), the same word
   everywhere; no "Read and archive", no "Mark read".
2. The `?` sheet: "archive", "read", "unread", "new message"; sending is
   "Ctrl+Enter" (Ctrl+Entrée).
3. The settings, "Agents": "Not for agents" (Pas pour les agents) for
   the choice, its group and the counts; nothing "set apart".
4. Adding an account: "GNOME's online accounts" (les comptes en ligne de
   GNOME). "Sign in again": "Not now" (Pas maintenant).
5. "Writing", a signature taken from Gmail: "Looking in your sent
   mail…" (Recherche dans tes mails envoyés…).

## 11. On the Gmail test account

The drafts tests on the test account have not been run since #236:
Drafts is now read with each message's size (`RFC822.SIZE`), which only
the bench's servers have answered so far. Before you accept, on purpose,
the label `hocus-owl-test-account` on the account as always:

```sh
OWL_TEST_GMAIL=<the test account's address> cargo nextest run -p owl-sync --run-ignored only gmail::drafts::
```

Two tests, both to pass, with no `EXPUNGE` and no `CLOSE` on the wire:

- `gmail::drafts::a_formatted_draft_replaced_keeps_its_label_then_is_discarded`
- `gmail::drafts::the_phone_s_version_raises_the_conflict_and_mine_is_kept`

## 12. Known and left open

For you to rule on, one line each:

- After "Keep the other version" on a draft written beside ours, our
  version stays in Gmail's Drafts until the draft's next upload, its
  send or "Delete".
- With "Keep both", the sheet may come back at each save from the phone
  (not tried on Gmail).
- A message rewritten elsewhere under our Message-ID stays in Drafts,
  neither read as a draft nor offered as a conflict.
- After three rounds without an id from the server, the draft is
  appended again (counted in the 300 MB).
- The reader shows a conversation's trashed mails among the others.
- The Trash record written when an empty draft closes cannot be undone.
- The gear is not reached by Tab: the pointer, a screen reader, or
  Ctrl+`,` for the open account.
- In a window 800 px high, the settings' parts scroll above the pinned
  block.
- At its start the window is light until the background process
  answers.
- A conversation half in Spam has the defect #276 fixed for the Trash:
  filed as #278, for Sprint 13.

## 13. What is left

Note here what is wrong; each point becomes a ticket.
