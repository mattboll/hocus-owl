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

| Step | Drafts seen through IMAP | Seen in the web tab |
|---|---|---|
| before | one: UID 1 in Drafts, its own thread | — |
| 1, edited in the web tab | one: **new** UID 2 and new X-GM-MSGID, **same** X-GM-THRID; the old one gone | one, with the added line |
| 2, replaced through IMAP (APPEND, `\Deleted`, `UID EXPUNGE`, all answered OK) | **two**: the old UID 2 still there, flagged `\Deleted`, still `\Draft` in All Mail; the new UID 3 in a **new thread** | — |
| 3, the web tab reloaded | — | **two** "owl-draft-test", one with the maintainer's line |

## Answer

- Gmail on the web saves a draft as a new message in the same thread and
  removes the old one: one draft, as a user expects.
- Through IMAP, "replace the draft" leaves the old one (Gmail answers OK
  to the expunge but keeps it, flagged `\Deleted`) and the new version
  starts a thread of its own: the user sees two drafts (SYNC-12, SYNC-13
  confirmed).
- So **drafts go through the Gmail API** (`drafts.update` keeps one draft
  and its thread); everything else stays IMAP. Decision 0002 becomes the
  mix it foresaw.
- The phone app's offline drafts are left for sprint 7.

## The Gmail API with GOA's token

GOA's token carries the `https://mail.google.com/` scope, which the API
accepts for every method, so we tried it read-only: `users.getProfile`
and `users.drafts.list`. Both refused, 403:

```
"Gmail API has not been used in project <GNOME's project> before or it is
disabled. Enable it by visiting …"  reason: accessNotConfigured
```

The scope is not the issue: the Gmail API is not enabled in GNOME's
Google Cloud project, which issues GOA's tokens, and we cannot enable it.
So **with GOA, the Gmail API is out of reach**: drafts through the API
need our own OAuth client (the task shared with Hocuspanda, later).
Until then, drafts go through IMAP, and sprint 7 has to find the IMAP
way that keeps one draft in Gmail (for instance: a reply draft carrying
In-Reply-To and References to stay in its thread, and the superseded
version moved to Trash rather than expunged; to try on the test
account).
