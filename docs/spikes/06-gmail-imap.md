# Spike 6: Gmail through IMAP

Issue #6 · decision 0002 · 2026-11-21 · code: `spikes/gmail/` (`gmail
caps`, `labels-timing`, `snap`, `diff`, `fill`, `probe`) · transcript:
`docs/spikes/raw/06-caps.txt` (address, IP and session removed)

## Answer so far

- **No QRESYNC on Gmail.** `ENABLE QRESYNC` answers an empty
  `* ENABLED`; `ENABLE CONDSTORE` answers `* ENABLED CONDSTORE`. So a
  client cannot learn expunges by MODSEQ (no VANISHED): it must compare
  UID sets (SYNC-31's rule holds).
- **CONDSTORE is there:** `SELECT … (CONDSTORE)` gives `HIGHESTMODSEQ`
  per mailbox (All Mail and INBOX each their own), and `MODSEQ` per
  message.
- **Capabilities** (Gimap, version gmail.imap-server_20261117): IMAP4rev1
  UNSELECT IDLE NAMESPACE QUOTA ID XLIST CHILDREN X-GM-EXT-1 UIDPLUS
  COMPRESS=DEFLATE ENABLE MOVE CONDSTORE ESEARCH UTF8=ACCEPT LIST-EXTENDED
  LIST-STATUS LITERAL- SPECIAL-USE APPENDLIMIT=35651584.
- **Mailbox names follow the account's language:** on this account (in
  French) All Mail is `[Gmail]/Tous les messages`, Drafts
  `[Gmail]/Brouillons`, Sent `[Gmail]/Messages envoyés` (modified UTF-7
  on the wire). The client must find them by their special-use flag
  (`\All`, `\Drafts`, `\Sent`, `\Trash`, `\Junk`, `\Flagged`,
  `\Important`), never by name.
- **Labels:** in All Mail, a mail sent to oneself carries `("\\Inbox"
  "\\Sent")`; seen from INBOX, the same message's X-GM-LABELS leave out
  `\Inbox`. X-GM-MSGID and X-GM-THRID are the same in every mailbox.
- **Timing of `UID FETCH 1:* (X-GM-LABELS)`:** 0.24 to 0.41 ms a
  message (about 25 to 40 s for 100,000 if linear); below.
- **A label set in another client bumps the message's MODSEQ**, in All
  Mail and in INBOX alike (11805 → 41305), and a new mailbox appears for
  a new label. So CONDSTORE's `CHANGEDSINCE` finds label changes made
  elsewhere: SYNC-32 holds, no need to re-read every label on each wake.
- **Gmail's snooze, seen through IMAP, is an archive**: the mail loses
  `\Inbox` (only `\Sent` left), no label, flag or mailbox says it is
  snoozed. Our client cannot tell a snooze from an archive, and must not
  try (needs S15).
- **Its return is the inbox's label given back, nothing more** (22
  November's snapshot, 8:10): `\Inbox` again beside `\Sent`, the same
  All Mail UID and Gmail ids, a new MODSEQ, its flags as they were, no
  label, flag or mailbox added. INBOX lists it under a new UID, after
  every other: a client keeping only INBOX would take it for a new mail;
  ours, which follows All Mail by `X-GM-MSGID`, sees a label set
  elsewhere, and says "de retour dans la boîte" (S15, triage.md section
  8), never a new mail.

## Seen since, by the gestures' tests (Sprint 6)

`owl-sync`'s `gmail::gestures::` on the test account, 2026-11-23:

- **A trashed message keeps its labels.** `UID MOVE` to `[Gmail]/Corbeille`
  takes `\Inbox` away, but a user label (`hocus-owl-test-account`) stays
  on the message in the Trash. The bench's Gmail layer strips them; the
  Trash's undo puts back what its record kept either way.
- **`[MODIFIED]` names sequence numbers.** A `UID STORE` whose
  `UNCHANGEDSINCE` failed is answered `* 3030 FETCH (FLAGS (\Seen) MODSEQ
  (43774) UID 3123)` then `OK [MODIFIED 3030] Conditional Store Failed
  (Success)`: 3030 is the message's sequence number, not its UID as RFC
  7162 asks. owl-imap reads it through the `FETCH` beside it.
- Everything else the bench's layer imitates held: `+FLAGS`, `±X-GM-LABELS`
  (`\Inbox`, a nested `Plus tard/<day>` made at first use, `Marqué
  important`), `COPYUID` on the way to and from the Trash, the
  same `X-GM-MSGID` after it, `DELETE` of an empty label after `STATUS`.

## Labels' timing

All Mail holding about 1,080 messages (the account filled through
APPEND, at about one message a second), two runs:

| Command | Messages | Time | Per message |
|---|---|---|---|
| `UID FETCH 1:* (X-GM-LABELS)` | 1,078 / 1,081 | 387 / 360 ms | 0.34 ms |
| `UID FETCH 1:* (FLAGS)` | 1,078 / 1,081 | 196 / 190 ms | 0.18 ms |
| `UID FETCH 1:* (X-GM-LABELS)` | 2,993 (two runs) | 1,233 / 727 ms | 0.24–0.41 ms |
| `UID FETCH 1:* (FLAGS)` | 2,993 (two runs) | 645 / 255 ms | 0.09–0.22 ms |

If it stays linear, re-reading every label of a 100,000-message account
takes about 35 s, and every flag about 18 s: affordable at start and
after a reconnection, not on every IDLE wake-up. With CONDSTORE,
`CHANGEDSINCE` limits the rest to what changed. To be measured again on
the fuller account.

## The gestures, and what the watcher records

`gmail snap NAME` saves, for every message whose subject starts with
"owl-": its UID in All Mail and in INBOX, X-GM-MSGID, X-GM-THRID,
X-GM-LABELS, FLAGS and MODSEQ; the HIGHESTMODSEQ of All Mail and INBOX;
the mailbox list. `gmail diff A B` compares two snapshots. Snapshot
`before-gestures` is taken.

| Step | In the test account's Gmail tab | Recorded |
|---|---|---|
| 1 | add a new label "owl-web" to the mail "owl-label-test" | the message's MODSEQ in All Mail and in INBOX (does it move?), its X-GM-LABELS, HIGHESTMODSEQ, a new mailbox "owl-web" |
| 2 | snooze the mail "owl-snooze-test" until tomorrow 8:00 | its labels and flags while snoozed (does `\Inbox` go? a new label or mailbox?), MODSEQ; then again after 8:00, when it comes back |

## Results

| Step | What the snapshots show |
|---|---|
| 1, label "owl-web" set in the web tab | X-GM-LABELS gains `owl-web`; MODSEQ 11805 → 41305 in All Mail and in INBOX; mailbox `owl-web` appears |
| 2, snooze until tomorrow 8:00 | the mail leaves INBOX; in All Mail its labels go from `\Inbox \Sent` to `\Sent`; MODSEQ moves; no new label, flag or mailbox |
| 2, after 8:00 (snapshot of 22 November, 8:10) | in All Mail its labels go from `\Sent` back to `\Inbox \Sent`, its UID kept (351), MODSEQ 41951 → 42715; in INBOX it is back under a new UID (100), after the mail that came while it was away; its flags unchanged (it was unread, and is); no new label, flag or mailbox for it |

The mail was unread when snoozed, so the snapshot cannot say whether
Gmail marks a returning mail unread: Plus tard's return (triage.md
section 8) marks its newest message unread itself, whatever Gmail would
do. The same snapshot shows the draft `owl-draft-test` gone from Drafts
(spike 7 worked on it meanwhile) and the label `hocus-owl-test-account`,
made by hand for the Gmail tests; neither is the snooze's.
