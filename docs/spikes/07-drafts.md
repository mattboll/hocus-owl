# Spike 7: one draft in two Gmail clients

Issue #7 · decision 0002 · 2026-11-21 · code: `spikes/gmail/` (`gmail
setup`, `snap`, `diff`, `draft-replace`)

The question (SYNC-12, SYNC-13): when the same draft is edited in
another Gmail client (here Gmail on the web; the phone app's own offline
drafts are left for sprint 7) and in ours through IMAP, how many drafts
exist at each step, under which UID, X-GM-MSGID and X-GM-THRID; can
"replace the draft" through IMAP keep one draft, or does it need the
Gmail API's drafts?

## So far

- The fixture: a draft "owl-draft-test" saved through IMAP (APPEND to
  the `\Drafts` mailbox, flags `\Draft \Seen`). It shows in All Mail with
  the label `\Draft`, X-GM-MSGID 1882487636920464568, its own X-GM-THRID.
- The steps that need the maintainer, in order, are below; after each,
  `gmail snap NAME` records the drafts mailbox and All Mail, and `gmail
  diff` says what changed.

| Step | Who | What | Recorded |
|---|---|---|---|
| before | us | snapshot `before-gestures` (taken) | the draft: UID 1 in Drafts, UID 353 in All Mail |
| 1 | maintainer | in the test account's Gmail tab: open the draft "owl-draft-test", add a line, close it | how many drafts; same or new UID, X-GM-MSGID, X-GM-THRID |
| 2 | us | `gmail draft-replace`: APPEND version 3, flag the old one `\Deleted`, `UID EXPUNGE` it | where the old one went (gone, Trash, All Mail), the new one's ids and thread |
| 3 | maintainer | reload the Gmail tab's Drafts: how many "owl-draft-test", and which text | what the web shows against what IMAP shows |

## Results

To be filled in after the steps.
