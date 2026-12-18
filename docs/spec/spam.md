# Spam: a sidebar entry, "Pas un spam", "Signaler comme spam"

Status: **approved** (the maintainer's answers of 2026-12-08, in
"Choices, confirmed" at the end), with the mockup's scenario S50 ("Au
Sprint 11" view). His first choices of 2026-12-08 are in issue #223. It extends
[triage](triage.md) (sections 2, 3, 5, 6, 11, 12) and reverses its
section 17's "Spam … never" for these two gestures only: hocus-owl
still never deletes from Spam and never empties it. Pitfalls SYNC-01,
SYNC-03, SYNC-04, SYNC-06, SYNC-14, SYNC-34, SYNC-41, SYNC-61, SYNC-80.

## In one page

The copy already holds spam (decision 0002: Gmail is synced from All
Mail plus Spam; copy.md section 2: Junk by its headers, its text
fetched when opened), and search finds it with `in:spam`. What the
maintainer lacks is a place to look, and the two gestures:

- **"Spam"**, last in the sidebar's places, with its unread count;
- **"Pas un spam"** on a mail of that list: back to the inbox;
- **"Signaler comme spam"** on a mail anywhere else.

**Safety framing** (needs §6.3): Gmail deletes Spam after 30 days, as
it does the Trash, so "Signaler comme spam" is treated as the Trash is:
**the user's own gesture only, never an agent's** (no MCP tool, and an
agent's record cannot hold it), a journal record written before
anything is sent, undoable at once and with `z`; for 30 days "Pas un
spam" brings it back. "Pas un spam" is a plain move back, the user's
own too. hocus-owl never sends `\Deleted` nor `EXPUNGE` in Spam, and
never empties it.

## 1. Where the account has a Spam

A role comes only from SPECIAL-USE (SYNC-80): the mailbox announcing
`\Junk`. Gmail always announces it (`[Gmail]/Spam`, localised: "Spam"
in French too). **On a plain server**: the entry and both gestures
exist when a `\Junk` mailbox is announced and the server has UIDPLUS
(triage.md section 12: moving gestures need it); else **no entry and no
gesture** (absent, not greyed). A folder merely named "Junk" or "Spam"
is not taken for one.

## 2. The sidebar entry and its count

- **"Spam"** (EN "Spam"), the last of the account's places: after
  "Tout le courrier", "Pas pour les agents" when it shows, and
  "Corbeille" (triage.md, section 11); `g !` goes to it
  (window-reading.md, section 12). Its icon
  is an octagon with an exclamation mark, in the kit's line style (the
  shield is "Pas pour les agents"'s).
- **Its count**: the unread conversations in Spam, in the kit's plain
  count (as "Tout le courrier"'s), never red, never blue; nothing at 0.
  Spam never colours the tray, never notifies, never counts in the
  room's number.
- **How fresh**: Gmail's Spam is caught up every 10 minutes with the
  Trash and Drafts (copy.md section 7, SYNC-61); a gesture of ours shows
  at once (the store re-points the message from `COPYUID`). Spam Gmail
  files by itself may show up to 10 minutes late: no extra connection
  for it.

## 3. The list in Spam

The same list as "Tout le courrier": conversations with a message in
`\Junk`, newest first, under day headers; **no folds**; checkboxes and
"Tout cocher". The head: "Spam" and the account's name, **nothing
under it** (confirmed: no line about Gmail's 30 days). **No banner**,
no warning colour, no "vider".

- **Rows** show the sender, the subject and the date; no snippet (the
  copy holds their headers only) and **no "texte pas encore copié"
  note**: in Spam that is the rule, not news.
- **Opening one** fetches its text, as Sprint 5 built for Junk, and
  marks it read as any opening does (triage.md section 2), as Gmail
  does: Spam's count drops (decided 2026-12-08). On the server that is
  `UID STORE +FLAGS (\Seen)` in `\Junk`, the one `STORE` sent there;
  "Non lu" takes it back the same way. Remote
  content stays off, as everywhere (needs §6.6); "suspect" (Sprint 5's
  chip) still shows where it applies.
- **The reader**, opened from Spam, shows the conversation's messages
  in `\Junk`; opened elsewhere, its other messages, as for the Trash.
- **A conversation half in Spam** (a reply arrived after the user
  reported it; #278, 2026-12-19) is "in Spam" in Spam and `in:spam`
  only, as one half in the Trash is in Corbeille only (triage.md,
  section 11, item 6). Everywhere else its row is its mail's out of
  Spam (unread, in the inbox, waiting, refused, as that mail is) and
  offers every gesture, each acting on that mail only; in Spam, Spam's
  gestures, on its mail in Spam.
- **Search**: unchanged. Spam stays out unless the query says
  `in:spam` or `in:anywhere` (search-mcp.md section 2); a result in
  Spam offers "Pas un spam" where others offer "Ranger".

## 4. The gestures

| | Signaler comme spam (`spam`) | Pas un spam (`not_spam`) |
|---|---|---|
| Who | the user only | the user only |
| Acts on | a conversation's messages but drafts and his own sent ones (those in `\Sent`), in the inbox or not (SYNC-34); never those already in `\Junk` or `\Trash` | the conversation's messages in `\Junk` |
| Locally, at once | out of every list but Spam | out of Spam, in the inbox, its unread state kept |
| Gmail | `SELECT` `\All`, `UID MOVE` to `\Junk`; `COPYUID` gives their Spam UIDs | `SELECT` `\Junk`, `UID MOVE` to `INBOX`; `COPYUID` gives their INBOX UIDs |
| Plain IMAP | `UID MOVE` from where each is to `\Junk`; never a copy (no `\Deleted`, no `EXPUNGE`): without MOVE, UIDPLUS and `\Junk` there is no Spam entry and no button | `UID MOVE` `\Junk` → `INBOX` |
| Its undo | `UID MOVE` out of `\Junk`: to `INBOX` for messages that were in the inbox, else to `\All` on Gmail (to the folder each came from on a plain server); then their labels back (`+X-GM-LABELS`) | `UID MOVE` back to `\Junk` (on Gmail from `\All`) |
| Key | `!` (Gmail's) | `!` on a conversation in Spam |
| Toast | "« <objet> » signalée comme spam" · "<n> conversations signalées comme spam", with Annuler; no second line (confirmed) | "« <objet> » n'est pas un spam : remise dans la boîte" · "<n> conversations remises dans la boîte" |
| Toast, EN | "“<subject>” reported as spam" · "<n> conversations reported as spam" | "“<subject>” is not spam: back in the inbox" · "<n> conversations back in the inbox" |

- **Gmail's mechanics** (SYNC-03): a move into `[Gmail]/Spam` takes the
  message out of every folder at once, `\Inbox` and labels; it leaves
  All Mail. Spam is not an `X-GM-LABELS` value, so the gesture is a
  move, never a label. The record keeps, **before sending**, each
  message's `X-GM-MSGID` (SYNC-41), whether it was in the inbox, its
  labels and its flags: that is its undo, whatever Gmail keeps
  [?: whether Gmail keeps a user label on a message moved to Spam, as
  it does for the Trash (spike 6); checked on the test account first].
  Flags are not touched: reporting does not mark read.
- **The way back** reads the messages' `X-GM-MSGID` again from
  `COPYUID`'s UIDs (the catalogue's open question 3, as for the Trash)
  and resolves the UIDs to move at sending time, never earlier
  (SYNC-41). A move from `\Junk` to INBOX puts the message back in All
  Mail with `\Inbox` [?: checked on the test account first, with the
  Trash's same question on a move into `\All`]. Its text is then
  copied as any mail of All Mail is (it had headers only).
- **Gmail's filter**: an IMAP move into Spam is the client's way of
  reporting; whether Gmail's filter learns from it as from its own
  button is Gmail's [?: not observable; nothing depends on it]. No
  `$Junk` or `$NotJunk` keyword is set on a plain server: a server that
  learns does it from the move (Dovecot with IMAPSieve does).
- **Order and crashes**: one command per step, each step's completion
  committed before the next (SYNC-06); a connection cut after sending is
  `checking`, settled by finding the messages by `X-GM-MSGID` (or
  `COPYUID`'s UIDs) in the destination before anything is sent again
  (SYNC-14), as the Trash's move is (triage.md section 3).
- **Offline or signed out**: shown at once, waiting, said in place;
  sent in order when the account is back (triage.md section 3).
- **After the gesture on the open conversation**, the reader opens the
  next one down the list, as every gesture does.

## 5. Where the buttons are

- **"Signaler comme spam"**, everywhere but Spam: in the **batch bar**
  after "Corbeille" (a ghost button in Corbeille's colour), and in the
  **reader's top bar**, after "Non lu" and "Corbeille" (triage.md,
  section 6), before the separator (one mail at a time is the usual
  case). Both read **"Spam"** with the octagon
  (the full words would wrap the reader's bar), the tooltip and the
  screen reader saying "Signaler comme spam (!)". Not on a row's hover
  (three buttons stay three).
- **"Pas un spam"**, in Spam (and on a Spam result of a search): the
  **row's hover**' first button (in place of "Ranger"; Plus
  tard leaves it), the **reader's top bar**'s first (in place of Plus
  tard and Ranger), the **batch bar**'s first, filled button. In Spam the batch bar is "Pas un spam", "Lu",
  "Décocher": no Plus tard, no Corbeille (gestures skip spam, below);
  `b` and `#` do nothing there either, over the rows checked or on the
  conversation open (#278: a key does what its bar offers).
- **Keys**: `!` (free today, in the window and the mockup) reports
  spam; on a conversation in Spam it is "Pas un spam". It joins the `?` sheet under "Trier": "Signaler comme
  spam, ou pas un spam dans Spam".
- **No confirming sheet**: unlike the Trash's (a whole sender's mail
  at once), a report is one gesture undone by `z`, kept 30 days.

## 6. Agents (MCP)

- **They read spam as today**: `search` with `in:spam` (search-mcp.md
  section 2), under the account's "read" right and "set apart" rules.
- **No spam tool, no unspam tool**. `spam` and `not_spam` are kinds an
  agent's record cannot hold (`owl-types`, as `trash`); the link refuses
  them on an `mcp` connection. The tidying tools already leave spam
  untouched (a gesture's targets skip messages in `\Junk`), so
  `move_to_inbox` on a conversation found with `in:spam` cannot bring
  it back: its spam messages are `moot`. The tool count does not change.
- **"Tout couper"** has nothing more to cancel.

## 7. The background process's side

- **The journal**: two new kinds, `spam` and `not_spam`, recorded with
  each target's place, labels and flags (section 4). `z` and Annuler
  undo them as any record, one per press, at any time (triage.md
  section 5).
- **The gesture guard** (owl-imap) gains: `UID MOVE` to `\Junk` from
  `\All`, INBOX or a synced folder; from `\Junk` (selected) to INBOX,
  to `\All` on Gmail, and on a plain server to the folder a `spam`
  record took the message from; in `\Junk`, `STORE` of `\Seen` only
  (opening a spam marks it read, section 3). Still never `\Deleted`,
  `COPY`, `EXPUNGE` or `CLOSE` in `\Junk`; spam's gestures need MOVE,
  UIDPLUS and `\Junk`.
- **The link**: `gesture` gains the kinds `spam` and `not_spam`;
  `places` (the sidebar) gains Spam and its unread count.
- **The store**: Spam's list and count read messages located in
  `\Junk` (as search's `in:spam` does today).
- **A mail the user reported and Gmail purged** (confirmed choice 3):
  its local copy is erased (its rows, its index entry, its blob once no
  other row names it), by the Trash's rule (triage.md section 12,
  "Safety", case 2) with `spam` in place of `trash`: its last journaled
  gesture is the user's own `spam` (not undone, not followed by any
  gesture), and a complete enumeration of `\Junk` and of `\All` (of
  every synced mailbox elsewhere) ended by a tagged OK finds it nowhere.
  Spam Gmail filed by itself, and any other absence, stays kept and
  marked `deleted_on_server`, as today (SYNC-01; daily-use.md section
  11). The journal's pruning keeps such a `spam` record as it keeps the
  `trash` one.

## 8. Tests

| Where | Test |
|---|---|
| The bench's Gmail layer | a `UID MOVE` `\All` → `\Junk` takes the message out of every label, INBOX included, and out of `\All`; a move `\Junk` → INBOX puts it back in `\All` with `\Inbox`; the same `X-GM-MSGID` both ways |
| owl-imap, the guard | the moves above let through; `\Deleted`, `UID EXPUNGE`, a `STORE` in `\Junk` but `\Seen`, a move from `\Junk` elsewhere, a move to a folder named "Spam" without `\Junk`: never written |
| owl-sync, SYNC-03 | report a conversation of three (one the user's own, in Sent): two `UID MOVE` to `\Junk`, the sent one untouched, no `EXPUNGE` nor `CLOSE` in the proxy's record; the store shows them in Spam only, no tombstone (SYNC-03's own test) |
| owl-sync, undo | report, then `z`: back in INBOX with their labels, unread ones unread; "Pas un spam" then `z`: back in Spam |
| owl-sync, SYNC-06, SYNC-14 | a kill between the move and its commit, the connection cut after the server answered: `checking`, found in the destination, no second move |
| owl-sync, plain IMAP (Dovecot) | with `\Junk`: both gestures and their undo; without `\Junk`, or without UIDPLUS: no entry, a `spam` record refused |
| owl-store | Spam's list and unread count on a seeded store; a conversation half in Spam, its row of the side that shows it (#278) |
| Safety, the erase | the user reports a conversation and the Gmail layer then purges it from `\Junk`: its rows, index entry and blob gone; spam Gmail filed and purged, a report undone then purged, an enumeration cut: each kept, `deleted_on_server` |
| Rights, MCP | an agent's `spam` or `not_spam` cannot be recorded; `move_to_inbox` on an `in:spam` conversation leaves it in Spam (`moot`); `search in:spam` unchanged; still sixteen tidying tools |
| Window (simulator) | the entry last, its count, absent on a server without `\Junk`; the Spam list's head with no line under it, its hover, batch bar and reader buttons; `!` in the inbox and in Spam; a conversation half in Spam, every gesture in the inbox, Spam's in Spam, `#` and `b` doing nothing there; both toasts in French and English; `z` |
| Gmail test account, on purpose (`gmail::`) | report, read back from a second connection and in Gmail's web page; labels after the move; "Pas un spam"; both undos; `X-GM-MSGID` kept or re-read |

## 9. Choices, confirmed

The maintainer's answers of 2026-12-08.

1. **No confirming sheet** for "Signaler comme spam": the toast's
   Annuler and `z` suffice; the Trash keeps its sheet.
2. **The local copy is erased** when Gmail purges a mail the user
   reported, as for the Trash (section 7); spam Gmail filed by itself
   stays kept.
3. **No "30 days" words**: neither a line under the Spam list's head
   nor a second line in the report's toast, which says only "« <objet> »
   signalée comme spam" with Annuler.
4. **The rest as written**: `!` both ways (report everywhere, "Pas un
   spam" in Spam); "Spam" in the reader's top bar as well as the batch
   bar; no agent gesture; on a plain server only with `\Junk` and
   UIDPLUS.
