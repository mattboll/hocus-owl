# 0002 — IMAP with Gmail's extensions, drafts through the Gmail API

Date: 2026-11-21 · Status: proposed

## Question

How does the client talk to Gmail (and to other providers): IMAP with
Gmail's extensions, the Gmail API, or both?

## What bears on it

- **A full local copy** of every account, kept current, offline-first.
- **The server is the truth; the phone sees everything** (needs §3): every
  state we set is a real server state the Gmail app shows.
- **Safety rules** (needs §6): read-only first, reversible actions only,
  never delete (but a draft the user discards), never send twice.
- **Distributable and open source**, with no server of ours: whatever we
  pick must work from the user's computer alone.
- **Gmail first**, any IMAP server
  next, Fastmail and Outlook later.
- **Push**: new mail must show within seconds, for the tray's dot.

## Proposal

- **IMAP is the one sync protocol**, with Gmail's extensions when the
  server announces `X-GM-EXT-1`:
  - Gmail is synced from **All Mail** (plus Spam, Trash, Drafts), never
    folder by folder: one copy per message, its labels from
    `X-GM-LABELS`, its identity `X-GM-MSGID`, its conversation
    `X-GM-THRID` (SYNC-10, SYNC-85, principle 3).
  - Changes: `CONDSTORE` (`CHANGEDSINCE`) for flags and labels, plus a UID
    enumeration for expunges, since Gmail does not offer QRESYNC [?]
    (SYNC-31, SYNC-32); QRESYNC where a server has it.
  - Push: `IDLE` on INBOX (and All Mail), renewed before 29 minutes, with
    a NOOP watchdog (SYNC-60, SYNC-61).
  - Changes go as deltas (`+FLAGS`, `+X-GM-LABELS`), journalled as
    intents before they are sent (principles 4 and 5; SYNC-06, SYNC-14).
  - Sending through SMTP submission, never twice, the outcome resolved by
    looking in Sent (SYNC-20 to SYNC-24).
- **No Gmail API in the first version.** It stays a measured option for
  two things IMAP does badly, if the spikes show IMAP cannot do them
  safely: drafts edited on two devices (SYNC-12, SYNC-13) and Gmail's
  settings that change what a delete does (SYNC-03).
- **Other providers** use the same engine without the Gmail parts. JMAP
  (Fastmail) is a later adapter behind the same store; Outlook needs OAuth
  only (0006) and is not in the first version.

Confidence: medium-high. The catalogue's rules make IMAP safe; what is
left uncertain is Gmail's behaviour, which only a test account settles.

## Why

- **The same scope either way.** IMAP needs `https://mail.google.com/`;
  the API's read scope is restricted too. Choosing the API saves no
  verification work (SYNC-71; 0006).
- **Push without a server.** The API's push goes through Cloud Pub/Sub: a
  topic in *our* Google Cloud project, Gmail given the right to publish to
  it, a `watch` renewed at least every 7 days [V Google push guide]. For a
  desktop app with no server, that means shipping credentials to our
  project in every copy, or polling `history.list`. IMAP IDLE needs
  nothing but the user's own connection.
- **The first copy.** IMAP: about 2,500 MB a day of download, a
  suspension of 1 to 24 hours beyond it, which locks the phone out too
  (SYNC-50, CONT-48). API: 6,000 quota units per user per minute, and a
  raw `messages.get` costs 60, so about 100 messages a minute, roughly a
  day of API time for 150,000 messages; Google also announces charges
  beyond the quota later in 2026 [V quota page]. Neither is fast; IMAP's
  limit is the better known, and the mockup already shows a 9-day first
  copy kept under it.
- **One engine.** Every other provider is IMAP. An API engine for Gmail
  is a second sync engine to test against every pitfall in the
  catalogue.
- **What the API would give** (the catalogue's list): an account-wide
  change feed with labels, stable draft ids, `batchModify` of 1,000
  messages, a send checked by id. Each has an IMAP answer in the
  catalogue's rules; the spikes check that those answers hold on Gmail.

## What would change it

- On a test account, label changes do not bump MODSEQ and a full label
  fetch of All Mail is too slow on a 150,000-message account (SYNC-32) →
  the API's `history.list` for label changes only (a mix).
- Drafts edited on the phone and here cannot be kept to one draft over
  IMAP (SYNC-12, SYNC-13) → the API's `drafts` for drafts only.
- Google ends app passwords for IMAP, and our OAuth client is verified
  anyway → the API costs nothing more, and a mix becomes cheaper.

## Spikes that settle it

All on a **test** Google account, never the user's.

1. **Gmail's capabilities**: is QRESYNC absent; does a label change (on
   the phone) bump the message's MODSEQ on All Mail; how long does
   `UID FETCH 1:* (X-GM-LABELS)` take on 100,000 messages? (Settles
   SYNC-31 and SYNC-32.)
2. **Drafts across devices**: edit one draft here, then in the phone app,
   then here: how many drafts exist, which UID and X-GM-MSGID each time?
   (Settles SYNC-12, SYNC-13; the mix or not.)
3. **IDLE in practice**: delay between a mail arriving and the IDLE
   notification, over a day with suspends and network changes. (Settles
   the tray dot's promptness.)
4. **The budget**: a resumable first copy that stops at a self-imposed
   1,500 MB and resumes with no message fetched twice (CONT-48's test,
   against a fake server first).
5. **Gmail's snooze** as seen through IMAP (needs S15, the catalogue's
   open question 12).

## What the spikes showed (2026-11-21, partly: spikes 6–8 continue)

- **QRESYNC is absent on Gmail; CONDSTORE is present** (spike 6:
  `ENABLE QRESYNC` answers an empty `ENABLED`). Expunges are found by
  comparing UID sets, as SYNC-31 says; flags and labels by MODSEQ.
- **Gmail's mailbox names follow the account's language**
  (`[Gmail]/Tous les messages`, `[Gmail]/Brouillons`): special-use flags
  only, never names.
- **The budgeted first copy works** (spike 8, against Dovecot): a daily
  budget kept through crashes, resumed with no message fetched twice;
  the day's bytes are counted from the durable fetch log.
- **Signing in through GOA** gives IMAP and SMTP with XOAUTH2 (spike 12).
- **A label set in another client bumps MODSEQ** (spike 6): label
  changes are found with `CHANGEDSINCE`; re-reading every label costs
  0.24–0.41 ms a message, for the start and reconnections only.
- **Gmail's snooze is an archive through IMAP** (spike 6): nothing marks
  it; the client follows the server and does not pretend to know.
- **Drafts: the Gmail API** (spike 7). Replacing a draft through IMAP
  leaves the old one (kept, flagged `\Deleted`, though the expunge
  answers OK) and starts a new thread: two drafts in Gmail. The web saves
  a new version in the same thread and drops the old one. **The
  decision becomes the mix: IMAP for everything, drafts through the
  Gmail API** (`drafts.create` / `drafts.update` / `drafts.get`).
- **But not with GOA's token** (checked the same day): the Gmail API
  answers 403 `accessNotConfigured`, the API not being enabled in GNOME's
  Google Cloud project that issues GOA's tokens; the scope itself would
  do. So the API's drafts need our own OAuth client (the task shared with
  Hocuspanda, later). Until then drafts stay on IMAP, and sprint 7 looks
  for the IMAP way that keeps one draft (spike 7's report).
- Still running: IDLE over a day, the snooze's return (reports completed
  tomorrow). Spike 7 used Gmail on the web; the phone app's offline
  drafts are left for sprint 7.

## Evidence

- Gmail push: "The Gmail API uses the Cloud Pub/Sub API to deliver push
  notifications"; a topic in the developer's project; "You must call the
  watch method at least once every 7 days"
  ([push guide](https://developers.google.com/workspace/gmail/api/guides/push)).
  [V]
- Gmail API quotas (read 2026-11-21): 6,000 units per user per minute;
  `messages.get` 20, or 60 with format full or raw; `history.list` 2;
  `messages.batchModify` 50; `drafts.update` 15; `messages.send` 100;
  "Charges for exceeding quota are planned for later in 2026"
  ([quota](https://developers.google.com/workspace/gmail/api/reference/quota)).
  [V]
- IMAP bandwidth: 2,500 MB a day of download, 500 MB of upload;
  suspension of 1 to 24 hours (SYNC-50). [V]
- Gmail's IMAP extensions: X-GM-MSGID, X-GM-THRID, X-GM-LABELS, X-GM-RAW
  ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
  [V]
- Gmail and QRESYNC: absent according to a 2015 comment on Thunderbird bug
  798667; no primary Google page lists the capabilities (SYNC-31). [?]
- Rust IMAP bricks (crates.io, 2026-11-21): async-imap 0.12.0 MIT OR
  Apache-2.0 (X-GM-* need our own parsing [?]); imap-codec 1.0.0 and
  imap-next 0.3.4, MIT OR Apache-2.0, a typed codec and a sans-I/O
  client. Which one: a spike against the fake Gmail server. [V versions]
- SMTP: lettre 0.11.24 MIT; mail-send 0.7.0 Apache-2.0 OR MIT. [V]
