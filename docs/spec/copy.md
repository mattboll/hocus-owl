# Sprint 3: the copy

Status: **proposed**, for the maintainer's approval. Tickets:
[sprint-3-tickets.md](sprint-3-tickets.md). Built on the approved
decisions [0002](../decisions/0002-sync-protocol.md),
[0004](../decisions/0004-storage-and-search.md),
[0005](../decisions/0005-mcp-server.md),
[0006](../decisions/0006-sign-in.md), spikes 6, 7, 8, 10, 11 and 12,
and Sprint 2's [foundations](foundations.md), which it extends and does
not redesign.

## In one page

The background process gets a network side. For each account it signs
in (GNOME's accounts with XOAUTH2, or an app password) and makes **a
full local copy, read-only**, in the mockup's S1 order: **the headers of
everything** (search by person, subject and date within the hour), then
**the last 30 days in full**, then **the rest, newest first**, under
**2,000 MB per rolling 24 hours** (Gmail allows 2,500), counted from a
durable ledger, so a crash never refetches a stored message nor
overspends (S30). Then it **keeps up**: IDLE on the inbox, CONDSTORE for
flags and labels, a UID comparison for what left, reconnection with
backoff. Only **visible** text is indexed; attachments' text comes from
a confined worker; conversations are Gmail's on Gmail, built from
References elsewhere. **Nothing changes on any server** (section 3).

At its end the maintainer adds the test account, then a real one, with a
temporary developer command (section 11), and ends with a complete local
backup, nothing changed on Gmail.

| Scenario | What this sprint gives it |
|---|---|
| S1 | The facts before copying (count, size, days), the three phases, pause, what arrived usable at once |
| S2 | Accounts apart: own store, connections, budget, sign-in, state |
| S3 | On-demand accounts: copied and searchable, no IDLE connection |
| S23 | Everything copied readable and searchable offline |
| S30 | A kill or a power cut mid-copy: it resumes, nothing fetched twice, nothing lost |
| S4, in part | A refused sign-in names the account, in plain words, once |

## 1. Programs and crates

| Crate | Builds | In Sprint 3 |
|---|---|---|
| `owl-imap` | lib | **New.** The read-only IMAP client: TLS, the wire guard, sessions, Gmail's items, error classes |
| `owl-mime` | lib | **New.** A raw message to what the store keeps: headers, dates, addresses, visible text, attachments. No I/O |
| `owl-sync` | lib | **New.** One account's sync: the copy, the budget, keeping up, conversations |
| `owl-extract` | `hocus-owl-extract` | **New.** The attachments' text worker (spike 10) |
| `owl-secrets` | lib | GNOME's accounts replace the stub |
| `owl-store` | lib | Migration 0002 (section 12) |
| `owl-link`, `owl-daemon`, `owl-cli` | | The sync status and its event; `add_account`, `start_copy`, `copy`; `hocus-owl status` in words; `hocus-owl dev add-account` |
| `owl-bench` | lib, tests | A Gmail layer in the fault proxy over Dovecot, a fake GNOME accounts service (section 13) |

`owl-store` knows no IMAP, `owl-imap` no SQLite, `owl-mime` neither.
Foundations put `hocus-owl-extract` in Sprint 4; it comes now, since the
copy feeds it (choice to confirm).

## 2. What is synced

Mailboxes are known by their special-use flag, never by name (spike 6:
`[Gmail]/Tous les messages`; SYNC-80, CONT-46), checked at every LIST.
Gmail mode is the server's `X-GM-EXT-1`, not the configuration's word:
an account set as Gmail without it stops with plain words.

| | Gmail | A plain IMAP server |
|---|---|---|
| Messages from | `\All` (bodies once per `X-GM-MSGID`, SYNC-10, CONT-45), `\Trash`, `\Junk` | every selectable mailbox (not `\Noselect`, `\NonExistent`) |
| Located only | `\Drafts` and INBOX: UIDs for IDLE and later sprints; drafts are in `\All` (spike 7) | — |
| Labels | `X-GM-LABELS`, read in `\All` only: from INBOX Gmail leaves `\Inbox` out (spike 6); the inbox is the `\Inbox` label (SYNC-32) | the mailbox is the place |
| Junk | headers only: hostile bodies, emptied by Gmail after 30 days | the same |
| Identity | `X-GM-MSGID` | (mailbox, UIDVALIDITY, UID), plus the blob's hash once fetched (CONT-30) |

An unknown label is created from LIST or from a message's labels, never
an error. Gmail's snooze is an archive through IMAP (spike 6): the copy
follows the server and never guesses why mail left the inbox.

## 3. Read-only, guaranteed

Sprint 3 sends nothing that changes a server's state. Three walls:

1. **No changing method.** `owl-imap`'s `ReadSession` offers a closed
   list: `capability`, `id`, `enable`, `authenticate`, `login`, `list`,
   `status`, `examine`, `unselect`, `uid_fetch`, `uid_search`, `noop`,
   `idle`/`done`, `getquotaroot`, `logout`; the library's session is
   private. Fetches use `BODY.PEEK[…]` (`BODY[]` sets `\Seen`);
   mailboxes open with `EXAMINE`, never `SELECT`.
2. **The wire guard**, in every build: every command line written is
   read (tag, verb, `UID` verb, fetch items; literals and SASL lines
   skipped) and only those verbs pass. Anything else (`SELECT`, `STORE`,
   `COPY`, `MOVE`, `APPEND`, `EXPUNGE`, `CLOSE`, `CREATE`, `DELETE`,
   `RENAME`, `SUBSCRIBE`, a fetch of `BODY[`, `RFC822`, `RFC822.TEXT`,
   any sequence-number `FETCH` or `SEARCH`) is not written: the
   connection closes, the account goes to `error` ("refused to send a
   changing command: a bug"), the refusal is counted and shown by
   `hocus-owl status --wire` with the verbs sent. Sprint 6 adds the
   journal's commands through a separate, explicit path.
3. **The server's own counters.** A read-only client never bumps a
   MODSEQ: tests snapshot every HIGHESTMODSEQ and every flag before a
   whole copy, its keeping up and reconnections, and find them equal
   after (Dovecot, with and without the proxy's Gmail layer, and the
   test account); the proxy's record holds only allowed verbs.

`COMPRESS=DEFLATE` stays off (the guard reads plain commands; whether
Gmail counts compressed bytes is open, SYNC-50). Gestures recorded
through the link stay `waiting` until Sprint 6.

## 4. The IMAP library: async-imap

Both are MIT OR Apache-2.0. **async-imap 0.12**: an async client on
tokio over any stream, Delta Chat's engine on Gmail and many servers
[?: to recheck], commands as strings. **imap-next 0.3 with imap-codec**:
a typed codec and a sans-I/O client, cleaner, younger, less used.
Neither documents `X-GM-*` parsing [?]. **Choice: async-imap**, behind
`owl-imap`: field use on Gmail weighs most, and the closed `ReadSession`
and the byte-level guard make strings safe. The first ticket feeds its
parser Gmail's documented FETCH lines (`X-GM-*` with quoted, escaped and
non-ASCII labels, `MODSEQ`) and ESEARCH answers; if it fails and
upstream will not take a fix soon, imap-next instead. No vendored fork.

Around it: rustls with the system's certificates, implicit TLS on 993,
plaintext only to loopback (tests: the proxy reads tags), TCP keepalive;
`ENABLE CONDSTORE`, `QRESYNC` and `UTF8=ACCEPT` where offered (Gmail:
no QRESYNC, spike 6), our modified UTF-7 codec otherwise; mailboxes
named in logs by local id. **Errors** become one enum (SYNC-52):
`Retry(after)`, `Reauth`, `UserAction(words)`, `Limited(until)`,
`Moot`, `Bug`, from the response code, the status and Gmail's texts.

## 5. Signing in

**GNOME's accounts** (decision 0006, spike 12), in `owl-secrets`, over
zbus on the session bus (in tests, the bench's bus only):

1. Find the account by the configuration's `goa-account`, else the
   Google account matching the address by the dots rule
   (`same_identity`: GOA keeps it as typed); the background process
   then updates the id.
2. Check provider `google`, `MailDisabled` and `AttentionNeeded` false,
   then `EnsureCredentials`.
3. `GetAccessToken` on `OAuth2Based`, for each connection and 5 minutes
   before expiry (GOA refreshes it): in memory only, its expiry on the
   monotonic clock, logged as 8 hex digits of its SHA-256. A token GOA
   gives no lifetime (`expires_in` 0) is taken as good for 50 minutes.
4. `AUTHENTICATE XOAUTH2`. On Gmail's refusal (a base64 JSON challenge,
   answered with an empty line, then `NO`), one new token, tried once; a
   second refusal is *needs sign-in*. Never a loop (SYNC-70).

**App passwords** come from the keyring (Sprint 2) through `LOGIN`; a
refusal is *needs sign-in* at once, a password does not refresh.

*Needs sign-in* stops the account's network work; its copy stays
readable; the user is told once (the window's prompt is Sprint 5).
Words, in English until the catalogue (Sprint 5), always naming the
account:

| What happened | Outcome | Words |
|---|---|---|
| No session bus, or GOA absent | unavailable | GNOME's online accounts are not available here, so Travail cannot sign in. |
| No GOA account for the address | needs sign-in | ada@example.com is no longer in GNOME's online accounts. Add it again, or sign in another way. |
| Mail off in GOA | needs sign-in | Mail is turned off for ada@example.com in GNOME's online accounts. |
| `AttentionNeeded`, or the token refused twice | needs sign-in | Google asks you to sign in to ada@example.com again, in GNOME's online accounts. |
| App password refused | needs sign-in | Gmail refused the app password of ada@example.com. Changing the account's password revokes them: create a new one. |
| "Application-specific password required" | needs sign-in | Gmail wants an app password for ada@example.com, not the account's password. |
| IMAP off in Gmail | user action | IMAP is turned off for ada@example.com in Gmail's settings (Forwarding and POP/IMAP). |
| Too many connections | retry | Gmail has too many connections open for ada@example.com, the phone's included. Trying again with one. |
| Bandwidth or command limit | limited | Gmail paused downloads for ada@example.com until about 14:20; the phone may be paused too. |
| Certificate refused | retry, slowly | The connection to imap.gmail.com could not be verified, so nothing was sent. Trying again in 30 minutes. |
| No network | offline | Offline: Travail's copy is readable and searchable here. |

## 6. The first copy

**Before it starts (S1)**, a survey, counted in the budget: LIST,
`STATUS` of each synced mailbox, `GETQUOTAROOT INBOX`, and `UID FETCH
1:* (RFC822.SIZE INTERNALDATE)` (about 50 bytes a message: 7 MB for
150,000), which gives the exact size, the last 30 days' share, the time
("the last 30 days: under an hour; everything: about 9 days") and the
free disk: the "Avant de copier" facts (Sprint 5's sheet, the developer
command now). Nothing is copied before the user confirms.

| Phase | What | Order | Checkpoint (with its data, SYNC-33) |
|---|---|---|---|
| 1. Headers | UID, `FLAGS`, `INTERNALDATE`, `RFC822.SIZE`, `MODSEQ`, Gmail's three ids, `BODY.PEEK[HEADER.FIELDS (From Sender Reply-To To Cc Bcc Subject Date Message-ID In-Reply-To References List-Id Auto-Submitted Content-Type)]`: about 1 KB | `\All` (or each mailbox) by UID ranges of 2,000, newest first; then Trash, Junk, Drafts | the mailbox's lowest UID done |
| 2. The last 30 days | whole messages, `BODY.PEEK[]` | INTERNALDATE, newest first, all synced mailboxes but Junk | the message's row, now `full` |
| 3. The rest | whole messages | newest first | the same |

After phase 1 every message is listed, counted and searchable by its
headers; a header-only message then becomes whole in place, through
Sprint 2's write order (blob, fetch log, row, index entry). A fetch asks
at most 200 messages or 20 MB, so little is in flight. New mail found
meanwhile is fetched whole at once, before the queue.

**The budget** (SYNC-50, CONT-48):

- **2,000 MB per rolling 24 hours per account** (`daily-budget-mb`, the
  mockup's "2 Go"), in UTC instants to survive restarts. Rolling: a
  calendar day would allow 2 GB at 23:00 and 2 GB more at 00:05.
- **Counted from a durable ledger**, never a counter saved now and then
  (spike 8's rule, found the hard way): before each command that
  downloads, a `transfers` row reserving its expected bytes is
  committed, then settled to the bytes received. A crash leaves the
  reservation counted: one batch overcounted at most, never
  undercounted. The fetch log stays the identity record that adopts a
  durable blob instead of fetching it again.
- **At the budget** the copy stops until enough bytes are 24 hours old
  (`limited`, with when it resumes). New mail still comes whole up to
  2,300 MB, then by headers until the window allows.
- **When Gmail says it is limited** (its texts, `[OVERQUOTA]`, a `BYE`
  naming them), the whole account stops, IDLE included: one hour,
  doubling to 24, never a tight retry.

**Resuming (S30).** Sprint 2's recovery runs; blobs only the fetch log
names are adopted, their message completed from them; the copy goes on
from its checkpoints. **A message whose bytes reached the disk is never
fetched again**; a kill costs at most the one in flight. A paused copy
stays paused across restarts.

**When the server moves the ground:**

- **UIDVALIDITY changes** (SYNC-02): never a wipe. On Gmail, `UID FETCH
  1:* (X-GM-MSGID)` re-maps the locations, no body is fetched again,
  HIGHESTMODSEQ is forgotten, flags and labels are read in full.
  Elsewhere, a match by Message-ID, size, INTERNALDATE and a hash of the
  header fields, ambiguous matches refused; unmatched UIDs are fetched
  again, and bytes that hash to a stored blob re-attach to its message.
  (Spike 8 stopped the copy here; this rule replaces that.)
- **Gmail hides mail** (SYNC-30, CONT-47), and IMAP cannot ask (GOA's
  token does not open the API, spike 7): no `\All` in LIST means All
  Mail is hidden from IMAP; a `\All` of exactly 1,000, 2,000, 5,000 or
  10,000 messages suggests a folder size limit. Each is a warning naming
  Gmail's setting; the copy is never called complete while it stands;
  nothing hidden is taken as deleted.
- **The disk fills**: the account pauses and says so (Sprint 2's rule
  4). **The quota** (SYNC-95): read daily; a warning above 90%.

## 7. Keeping up

**At most two connections per account** (SYNC-51; Gmail allows 15,
shared with the phone): *watch*, in IDLE on INBOX; *work*, for the copy
and the catch-ups, which pass before the next copy batch.

- **IDLE** (SYNC-60): left with `DONE` and taken again after 30 s
  without a change, which proves the link (two short lines each way, no
  mailbox examined again); a go-ahead or a `DONE` unanswered within 15 s
  is a dead link. **A dead link under IDLE is found within 45 s** (#84):
  *work*'s connection, idle since or hearing nothing for 15 s, is then
  closed too (both share the network), and the account reconnects:
  "offline" at once when the network is gone, after the 30 s connect
  timeout when nothing answers ("connecting" meanwhile). TCP keepalive
  stays, for the system's own view. Any `EXISTS`, `EXPUNGE` or `FETCH`
  wakes a catch-up (spike 8: mail seen 1 to 4 s after it was sent).
- **A catch-up** on *work*: `EXAMINE … (CONDSTORE)`; UIDs above the
  stored UIDNEXT fetched whole; `UID FETCH 1:* (FLAGS X-GM-LABELS)
  (CHANGEDSINCE m)` for flags and labels (a label set elsewhere bumps
  MODSEQ, spike 6; SYNC-31, SYNC-32); when EXISTS differs from what the
  store expects, a UID enumeration (ESEARCH where offered) finds what
  left; `VANISHED` replaces it where QRESYNC exists. The checkpoint
  commits with the changes. A catch-up never writes a message's state
  older than the store's (#99): each place keeps the MODSEQ its state was
  read at (a catch-up's or the sender's answer), and a read below it is
  dropped; without MODSEQ, a message the sender settled since the
  catch-up began reading keeps the answer, and HIGHESTMODSEQ does not
  move, so the next catch-up reads it again.
- **When**: `\All` on each IDLE wake (gathered over 2 s) and every 3
  minutes; Trash, Junk, Drafts every 10 (SYNC-61); on a plain server a
  STATUS sweep every 5 minutes, examining only mailboxes whose counters
  moved (without CONDSTORE, flags read in full then).
- **Every flag and label read again** (0.24–0.41 ms a message on Gmail,
  spike 6: about 35 s for 100,000) at start and after a reconnection
  that follows a break; never on an IDLE wake, nor after a planned
  renewal (IDLE's, the token's, Gmail's 24-hour cut), which keeps its
  checkpoints.
- **What left the server** is never deleted here (SYNC-01, CONT-31):
  gone from `\All` (elsewhere, its mailbox) by a complete enumeration
  ended by a tagged OK, a message becomes `deleted_on_server`, kept and
  searchable; gone from a label, it loses the label; a cut enumeration
  changes nothing. A draft replaced on the phone leaves its last version
  so (spike 7).
- **Reconnection**: per account, monotonic, 2 s doubling to 5 minutes,
  ±20% jitter. A resume from suspend (boot-time clock ahead of the
  monotonic one) closes every socket without `LOGOUT` and reconnects
  (SYNC-51). A connection is renewed at a batch boundary before its
  token expires; Gmail closing it at expiry is planned. A `NOOP` every 4
  minutes on an idle *work* connection (60 s to answer) finds dead
  links. "Too many simultaneous connections": *work* alone, polling
  INBOX every 2 minutes, for an hour. Accounts never wait on each other
  (principle 9).
- **A panic in an account's sync** is that account's alone (#287): the
  account goes to `error` with a bug's words ("Travail stopped on a bug
  of Hocus Owl: its sync stopped short."), as the wire guard's refusal
  does (section 3), and its sync starts again after the reconnection's
  backoff above, sooner at the user's next gesture (the copy started or
  resumed, signed in again); a turn that ends without one resets it. The
  other accounts go on, and so does the process. The log names the
  account by its id, the panic by its place, never its message. The
  sync never ends unasked: only the process's stop or the account's
  removal ends it.

| Mode (S3, S32) | The copy | Keeping up |
|---|---|---|
| notify | yes | IDLE and the sweeps above |
| window only | yes | the same; notifications and the tray differ (Sprints 5, 8) |
| on demand | yes, complete | no IDLE: a catch-up at start, every 30 minutes, and when the window opens it (Sprint 5) |

**Pause** (S1) stops the copy's phases; new mail and changes keep coming
(choice to confirm). A paused or on-demand account holds one connection
at most.

## 8. Messages

**Parsing**, in `owl-mime` on a blocking thread (a panic is caught; the
message is kept with its IMAP headers, `parsed = failed`), through
**mail-parser 1.0.1** (Apache-2.0 OR MIT, `full_encoding`): RFC 8621
body lists, damage flags, its limits, lazy decoding (CONT-20, CONT-21,
CONT-26); WHATWG charset labels and UTF-7 (CONT-41); no label and
invalid UTF-8: **chardetng** (Apache-2.0 OR MIT) on a prefix, the guess
stored (CONT-42); `<meta charset>` neutralised (CONT-43); encoded words
joined, jsmime's table as a conformance test (CONT-44). Kept: the
threading ids (msg-id tokens only, CONT-49), subject, addresses, the
Date header and its source (SYNC-90), damage flags (the reader's banner,
Sprint 5), and **attachments**: RFC 8621's plus every named non-text
part shown inline (CONT-21), names decoded by CONT-22's precedence
(display and save forms are the window's, CONT-23); a nested
`message/rfc822` is one `<Subject>.eml` whose words index under the
outer message (CONT-25). No message is refused for its name, charset or
structure.

**Visible text** (decision 0005, CONT-18), what the index holds and
agents will read: text parts as they are; HTML parsed by html5ever (MIT
OR Apache-2.0), `script`, `style` and `head` dropped, then every element
hidden in CONT-18's six ways by an inline style or a `<style>` rule with
a simple selector (tag, class, id; simplecss, Apache-2.0 OR MIT), the
rest turned to text by html2text (MIT). With both parts, the HTML's
visible text wins, being what the reader shows; hidden characters are
counted, for the window's indicator. Spike 11's method, extended to
style sheets; the renderer's layout replaces it in Sprint 5, when a
new `visible_version` has every whole message checked again from its
blob by the set-apart rescan, indexed anew with its verdict.

**Attachments' text** (decision 0004, CONT-56, spike 10): `pending`
until read, the mail indexed before. One `hocus-owl-extract` at a time,
at low priority, takes one decoded part on stdin (over 50 MB:
`too_large`) and writes text on stdout, under `RLIMIT_AS` 1 GiB,
`RLIMIT_CPU` 10 s, 15 s of wall clock, an empty environment, no network
(its own namespace where allowed), output capped at 2 MB through
`take(limit + 1)`. PDF through pdf-extract (MIT; a recursive form
overflows its stack and only the worker dies), DOCX, PPTX, ODT through
zip and their XML, XLSX and ODS through calamine (MIT). Zips checked
first: 10,000 entries, a ratio of 100, 200 MB, two levels. Images never
decoded; OCR, legacy `.doc`, encrypted files: name only. Each outcome is
the attachment's status (Sprint 2's list).

## 9. Conversations

On Gmail, a conversation is an `X-GM-THRID`, as the phone acts on it
(SYNC-34, SYNC-85, foundations; CONT-51 would show our own threading,
but triage must match the phone). Elsewhere, References threading after
JWZ and RFC 5256, kept as messages arrive (phase 1 brings every
reference): a message joins the thread of any id it references, threads
it links merge, a missing parent is a placeholder, a loop is ignored
(CONT-49). The subject joins two messages only when neither has
references, the base subject (CONT-50's prefixes, kept as data) has 4
characters or more and is not on a stop-list, the people overlap and
the dates are within 30 days. `Thread-Index` waits.

## 10. What the background process reports

The link's `status` gains a `sync` object per account, and a `sync`
event carries it when it changes (at most once a second); both keep
protocol 1.

```json
{"state": "copying", "words": "Copying the last 30 days: 812 of 1,904.",
 "copy": {"phase": "recent", "headers": [48213, 48213], "recent": [812, 1904],
          "rest": [0, 46309], "bytes": [1240000000, 21000000000], "days_left": 9},
 "budget": {"used": 1210000000, "of": 2000000000, "resumes_at": null}, "warnings": []}
```

`state`, an enum: `waiting_to_start`, `connecting`, `copying`,
`paused`, `limited` (`resumes_at` in UTC, for people), `up_to_date`,
`offline`, `needs_sign_in`, `unavailable`, `disk_full`, `error`, each
with plain `words`; warnings `all_mail_hidden`, `folder_limit`, `quota`.
The window draws the mockup's copy panel from it (Sprint 5).
`hocus-owl status` prints it in words ("Travail, ada@example.com:
copying the last 30 days, 812 of 1,904; 1.2 GB of today's 2 GB; about 9
days left."), `--json` as objects. Logs never hold an address.

## 11. Adding an account in Sprint 3: a temporary developer command

Accounts are added in the window, in plain words (S1; the standing
rule), and the window comes in Sprint 5. Until then, so the maintainer
can try the test account and a real one, **`hocus-owl dev add-account`**
is a developer command, documented as such in `CLAUDE.md`, saying when
run that it goes away in Sprint 5, **replaced by the window's "Ajouter
un compte"**, which uses the same link requests:

```sh
hocus-owl dev add-account --name Travail --address ada@example.com        # GNOME's accounts
hocus-owl dev add-account --name Perso --address ada@example.net --app-password --presence on-demand
hocus-owl copy pause travail        # the copy panel's button, until Sprint 5
```

It asks the background process (`add_account`), which alone writes the
configuration and the keyring; an app password is read without echo,
never an argument, never logged. With GNOME's accounts it finds the
account by the dots rule, or says how to add it (GNOME's Settings;
outside GNOME, started with `XDG_CURRENT_DESKTOP=GNOME`, spike 12).
It prints the survey's facts (what, where, how much space, how long,
nothing changes on Gmail) and asks "Start the copy? [y/N]"
(`start_copy`).

**Confirmed by the maintainer** (2026-11-21): a developer command for
this sprint only, **removed in Sprint 5** when the window's "Ajouter un
compte" arrives. Its help (`hocus-owl dev add-account --help`) and every
run say so, and `CLAUDE.md` lists it as temporary.

## 12. The store and the configuration

**Migration 0002**, under Sprint 2's rules and with its test (a v1 store
with rows, migrated, every row kept):

- `messages` takes header-only rows: `content` (`headers` | `full`), the
  blob empty until `full`. SQLite cannot relax `NOT NULL` in place: the
  table is rebuilt by SQLite's documented procedure, every row and id
  kept, in the migration's transaction (choice to confirm). New columns
  `thread`, `in_reply_to`, `damage`, `charset_guess`, `hidden_chars`,
  `parsed`; new tables `refs` (message, referenced id) and `threads`
  (id, `gm_thrid`).
- `mailboxes` gains `synced`, `headers_floor`, `exists_seen`,
  `last_full_read`; `meta` gains `visible_version`.
- `transfers`, the budget's ledger (UTC instant, kind, bytes reserved,
  bytes received); `sync_state`, one row (the copy's phase, paused, the
  survey's facts, warnings).

New calls: put headers; complete a header-only message (its index entry
replaced in the same transaction); mark a location gone; re-map UIDs;
reserve and settle; the copy's queue.

**Configuration**, two keys per account in `defaults.toml`:
`daily-budget-mb = 2000`, and `imap = "host:port"` for `provider =
"imap"` (Gmail's host comes from GOA, else `imap.gmail.com:993`).

## 13. Tests

**In CI**, with the bench's private Dovecot, fault proxy and keyring
(Sprint 2), and two additions to `owl-bench`:

- **A Gmail layer in the fault proxy** (Sprint 2's, which already cuts
  each way into lines and literals), over Dovecot: no Gmail server of
  our own. Switched on per test, it rewrites only what this sprint's
  tests need. Commands: `X-GM-MSGID`, `X-GM-THRID`, `X-GM-LABELS` in a
  `UID FETCH` become items Dovecot knows (its GUID, `FLAGS`), and the
  answers get the Gmail items back: `X-GM-MSGID` derived from the GUID
  (the same in every mailbox and across a UIDVALIDITY bump), `X-GM-THRID`
  from a thread map the test sets (by default the message's own id),
  `X-GM-LABELS` from Dovecot keywords and mailboxes. `\All` is a Dovecot
  virtual mailbox over every mailbox but Trash and Junk, so a message has
  a UID there and one in INBOX. `CAPABILITY` gains `X-GM-EXT-1` and loses
  QRESYNC; LIST shows localised special-use names (French, German
  `[Google Mail]`), translated back in commands; on demand, `\All` left
  out of LIST, `AUTHENTICATE XOAUTH2` checked against the fake GOA's
  tokens (accepted: a `LOGIN` to Dovecot; refused: Gmail's JSON
  challenge, then `NO`), and Gmail's limit and connection texts. A
  folder size limit is a Dovecot account holding exactly 1,000 messages.
- **A fake GNOME accounts service** on the bench's private bus: dotted
  identities, Mail off, attention needed, expiring tokens.

| Pitfall | Test |
|---|---|
| Read-only (§3) | the guard refuses every changing verb, in lowercase and around literals too; after a whole copy, keeping up and reconnections, every HIGHESTMODSEQ and flag unchanged (Dovecot, with and without the Gmail layer), only allowed verbs recorded |
| SYNC-01, CONT-31 | an enumeration cut after 400 of 1,000 UIDs: nothing marked; a message expunged by "the phone": kept, `deleted_on_server`, still found |
| SYNC-02, CONT-48 | UIDVALIDITY bumped with bodies stored: no body fetched again (Gmail layer); re-matched by content on Dovecot, two sharing a Message-ID left unmatched |
| SYNC-08 | checkpoints erased: a fresh comparison, no tombstones; the disk refused mid-copy: paused, then resumed |
| SYNC-10, CONT-45 | 50 messages, 20 with 2–4 labels, plus INBOX and Drafts locations: 50 rows, 50 blobs, each body fetched once |
| SYNC-30, CONT-47 | All Mail hidden; `\All` of exactly 1,000: a warning naming the setting, never complete, nothing marked |
| SYNC-31, SYNC-32 | "the phone" expunges 3, flags 2, removes `\Inbox` from 4, labels 2: one catch-up matches the server; the same with QRESYNC on and hidden on Dovecot |
| SYNC-33 | a kill between a catch-up's fetch and its commit: the changes applied once |
| SYNC-50, S30 | 2,000 messages, a scaled budget, a test clock: every rolling window under budget; 20 random kills: every message byte-identical, total bytes ≤ 1.05 × the mailbox, no durable message fetched twice |
| SYNC-51 | the proxy's limit of 3 and three suspends: never more than 2 connections from us, none left open |
| SYNC-52, S2 | `NO [UNAVAILABLE]` three times: growing delays, then done; a second account syncs meanwhile |
| SYNC-60 | the watch connection frozen: the dead link found within the timeout, the new mail shown; the session closed at the token's expiry: no visible error; up to date and idling, every connection cut: `offline` at once; frozen: `offline` within IDLE's check and `DONE`'s timeout (#84) |
| SYNC-61, S3 | a change in Trash seen within its sweep; an on-demand account opens no IDLE and ends complete |
| SYNC-70 | the token refused: one new token, then *needs sign-in*, no more logins, search still works; signed in again, the copy resumes |
| SYNC-80, CONT-46 | German `[Google Mail]`, `[Gmail]/Tous les messages`, labels `Projets/Été` and `a/b/c`: roles by flags, labels intact; a renamed label: no tombstone |
| SYNC-85, CONT-49, CONT-50 | three messages chained by References in two `X-GM-THRID`: two conversations; CONT-49's and CONT-50's cases off Gmail |
| SYNC-90, SYNC-95 | no Date header: sorted by INTERNALDATE, marked `internal`; the quota at 91%: a warning |
| S23 | the proxy refusing all: `offline`, backoff growing, search and reading work; back online, one catch-up |
| CONT-18 | the six hidden variants: only "Lunch at noon?" indexed, `INSTRUCTIONS` finds nothing |
| CONT-20–26, CONT-41–44 | each pitfall's test, on our fixtures and mail-parser's RFC 8621 ones; jsmime's tables as data (licence notices kept) |
| CONT-30 | two messages without Message-ID, same Date and size: two messages |
| CONT-56 | spike 10's bomb, recursive PDF and huge image: the worker dies or refuses, the mail is found, the status set |
| S4, in part | each row of section 5's table: its outcome and its words |

Each new test runs 20 times in a row under load before its merge.

**On the Gmail test account, on purpose only** (`OWL_TEST_GMAIL`,
`#[ignore]`, never in CI), refusing an account without the label
`hocus-owl-test-account` (foundations), with the session's GOA token for
that identity only: sign-in and the dots rule; the whole copy under a
20 MB budget, killed twice, resumed; every flag and label unchanged by
it (HIGHESTMODSEQ too, when no mail arrived); a mail the helper appends
to INBOX seen within a minute (Gmail's IDLE tells of it later than
Dovecot's: the test prints the delay; the bench keeps 10 s, #62); a label
it sets seen at the next catch-up; a session kept past its token's
expiry (an hour, a test of its own). The
helper plays the phone and may write to the test account; the product
never does.

**The maintainer's acceptance**: the test account, then a real one,
through `hocus-owl dev add-account`; `status` through the phases;
`status --wire` with no changing command; `hocus-owl check` at the end;
Gmail's web page unchanged.

## 14. Left for later, on purpose

| What | When |
|---|---|
| The query language, MCP's reading tools, set apart | Sprint 4 |
| "Ajouter un compte", "Avant de copier", the copy panel, the sign-in prompt, Junk bodies fetched when opened, the renderer's visible text | Sprint 5 |
| Sending gestures (their own path past the guard), `UNCHANGEDSINCE` | Sprint 6 |
| Drafts: APPEND, then the old version `UID MOVE`d to `\Trash`, never `\Deleted` + `EXPUNGE` (spike 7) | Sprint 7 |
| Pruning replaced draft versions and old Junk headers | Sprint 8: [daily-use](daily-use.md) section 11 (draft versions pruned; Junk headers kept, its confirmed choice 9 of sections 4 to 12) |
| `COMPRESS=DEFLATE`, once the guard reads inside it and Gmail's counting is known; TNEF, uuencode, `Thread-Index`, OCR | later |

## Choices, confirmed

Approved with the spec by the maintainer on 2026-11-21.

1. **async-imap**, imap-next only if its parser fails on Gmail's lines.
2. **The budget**: 2,000 MB per rolling 24 hours; new mail to 2,300 MB.
3. **Junk**: headers only (bodies opened on demand later); Trash whole.
4. **Pause** stops the copy only; new mail and changes keep coming.
5. **On-demand accounts**: no IDLE, a catch-up every 30 minutes.
6. **Visible text** from styles now, from the renderer in Sprint 5.
7. **Attachments' text** extracted from this sprint, not Sprint 4.
8. **Migration 0002 rebuilds `messages`** (every row kept) for
   header-only messages, rather than a table every reader must join.
9. **Gmail's conversations** (`X-GM-THRID`) on Gmail, not CONT-51's own
   threading.

Settled since (2026-11-21): no Gmail server of our own, a Gmail layer in
the fault proxy over Dovecot instead (section 13); `hocus-owl dev
add-account` confirmed as temporary, removed in Sprint 5 (section 11).
