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
- That replace was the naive one. The IMAP way Gmail expects (below)
  keeps one draft in its thread: **drafts stay on IMAP.**
- The phone app's offline drafts are left for sprint 7.

## The IMAP way that keeps one draft (`gmail drafts-test`)

On Gmail an expunge only takes a label away (SYNC-03); deleting is moving
to the `\Trash` mailbox (`[Gmail]/Corbeille` on this account). So a new
version is saved, then the old one is moved to the Trash:

| Case | What was done | Result through IMAP |
|---|---|---|
| A, a new message | v1 APPENDed; v2 APPENDed with the same Subject and `References: <v1's Message-ID>`; v3 APPENDed without References | v2 **in v1's thread**; v3 in a **new** thread |
| A, then | `UID MOVE` v1 and v3 to the Trash | Drafts: **one** draft (v2); All Mail: one `\Draft`; the Trash keeps v1 and v3, still labelled `\Draft`, until Gmail empties it (30 days) |
| B, a reply to "owl-label-test" | v1 and v2 APPENDed, each with `In-Reply-To` and `References` to the original's Message-ID; `UID MOVE` v1 to the Trash | v1 and v2 **in the original's thread**; Drafts: **one** draft (v2); v1 in the Trash |

So the rule for sprint 7: each new version carries the thread's
`In-Reply-To`/`References` (for a new message: `References` to the
previous version's Message-ID), is APPENDed to `\Drafts`, then the
previous version is `UID MOVE`d to `\Trash`: the user's own draft being
replaced, the one deletion the safety rules allow. Never `\Deleted` +
`EXPUNGE` (it leaves the draft in place on this account).

**Checked in the web tab** by the maintainer: exactly one draft
"owl-draft-new-…" and one "Re: owl-label-test", each with its newest
text. The test drafts were then moved to the Trash (`gmail
drafts-cleanup`).

The account's IMAP setting "When a message is marked as deleted and
expunged from the last visible IMAP folder" cannot be read through IMAP;
it is unknown (the maintainer can read it in Gmail's settings, tab
"Transfert et POP/IMAP"). What was seen: after `\Deleted` and
`UID EXPUNGE`, the old draft stayed in Drafts, flagged `\Deleted`.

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
So **with GOA, the Gmail API is out of reach**; it would need our own
OAuth client. Drafts do not need it: the IMAP way above keeps one
draft.

## Sprint 7: what the sending tests answered (2026-11-24)

Sprint 7 was cut to sending only (sprint-7-tickets.md, "The MVP cut"):
drafts stay on this computer, so nothing below was asked of Gmail's
Drafts. The answers come from `owl-sync`'s `gmail::sending::` tests, run
on the test account through the product's outbox, every message sent to
the test account's own address and no other.

The catalogue's open questions:

- **Question 5, sent copies** (pitfalls-sync.md): with `smtp.gmail.com`,
  Gmail's copy **keeps our Message-ID**; it is found in All Mail by
  `X-GM-RAW "rfc822msgid:…"` about **1.4 s** after Gmail's `250` to the
  final dot (two runs: 1.35 s, 1.41 s). A message to the account itself is
  **one** message in All Mail, labelled `\Inbox` and `\Sent`. A reply
  carrying `In-Reply-To` and `References` joins the original's
  X-GM-THRID. Not tried: the Gmail API's view (out of reach with GOA's
  token, above), a Send-As alias (Sprint 10, #103), an APPENDed copy (we
  never APPEND to Sent on Gmail).
- **Question 14, Gmail behaviours** (pitfalls-content.md):
  - `rfc822msgid:` **works** through X-GM-RAW.
  - **Bcc in the Sent copy**: with the one recipient in the envelope
    alone (no `Bcc:` in the bytes submitted), Gmail's copy **holds a
    `Bcc:` field** naming it, and no `To:`. Gmail writes it itself; what
    recipients get is the bytes we submitted.
  - A custom header or label on a draft surviving an edit in the phone
    app: **waits for drafts on Gmail** (deferred to Sprint 10).
- **Question 4, drafts edited on the phone** (pitfalls-sync.md): **waits
  for drafts on Gmail** (deferred to Sprint 10), with the maintainer's
  steps by hand.

Also seen: Gmail's submission server announces `SIZE 35882577` (the
bench's `GMAIL_SIZE`), IMAP `APPENDLIMIT=35651584` as in spike 6. A cut
after the final dot, made by the bench's fault proxy holding Gmail's
answers back until the session gave up on the dot's: the entry went
`unknown`, then `checking`, then `sent` by the look in All Mail, one
submission and never a second (SYNC-20).
