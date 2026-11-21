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
- **Timing of `UID FETCH 1:* (X-GM-LABELS)`:** 0.34 ms a message on about 1,080 (about 35 s for 100,000 if linear); below.
- **A label set elsewhere, and Gmail's snooze:** waiting for the
  maintainer's gestures in Gmail on the web (below).

## Labels' timing

All Mail holding about 1,080 messages (the account filled through
APPEND, at about one message a second), two runs:

| Command | Messages | Time | Per message |
|---|---|---|---|
| `UID FETCH 1:* (X-GM-LABELS)` | 1,078 / 1,081 | 387 / 360 ms | 0.34 ms |
| `UID FETCH 1:* (FLAGS)` | 1,078 / 1,081 | 196 / 190 ms | 0.18 ms |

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

To be filled in after the gestures.
