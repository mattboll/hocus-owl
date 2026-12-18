# Sprint 2: the foundations

Status: **proposed**, for the maintainer's approval. Tickets:
[sprint-2-tickets.md](sprint-2-tickets.md). Built on the approved
decisions [0001](../decisions/0001-language-and-ui.md)–[0006](../decisions/0006-sign-in.md)
and the spike reports in [docs/spikes/](../spikes/).

## In one page

Sprint 2 builds what every later sprint stands on; nothing is visible
and nothing talks to Gmail yet (Sprint 3). **One background process is
the only writer**: of each account's store (raw messages as files, the
rest and the search index in one SQLite file, safe from a kill at any
step and from a full disk), of the configuration and of the keyring. The
window and the MCP server, later, read the store directly and ask that
process for every change over a local socket, whose protocol is fixed
here. Every change is first a record in **the journal of gestures**,
which says who asked and how to undo it. **The test bench** gives each
test a private Dovecot, a fault-injecting proxy and a private keyring;
the Gmail test account is used on purpose only, never in CI. **CI** is one
lean job (the repository is private: about 2,000 minutes a month).

The maintainer can check: CI green on `sprint/2`, and `hocus-owl status`
answering from a background process running on invented mail (the pull
request shows it).

## 1. Programs and crates

| Crate | Builds | What it is |
|---|---|---|
| `owl-types` | lib | The shared vocabulary, no I/O: account ids, message identities, gestures, rights, who acts |
| `owl-config` | lib | Where things live (XDG paths); the configuration file |
| `owl-secrets` | lib | Secrets in the keyring (oo7); the sign-in interface |
| `owl-store` | lib | One account's store: blobs, SQLite, search index, journal, migrations, recovery |
| `owl-link` | lib | The local socket's protocol: messages, framing, handshake |
| `owl-daemon` | `hocus-owl-daemon` | The background process, the one writer |
| `owl-cli` | `hocus-owl` | The command: `status` now; `mcp --agent NAME` (Sprint 4); without argument, the window (Sprint 5) |
| `owl-bench` | lib, tests only | The test bench |

`owl-store` knows nothing of sockets or IMAP, `owl-link` nothing of
SQLite; only `owl-daemon` writes a store. Later: `owl-sync` (Sprint 3),
`owl-mcp` and `hocus-owl-extract` (Sprint 4), `hocus-owl-window` (iced,
started by `hocus-owl`) and `hocus-owl-reader` (Blitz) in Sprint 5.

## 2. Where things live

| What | Path |
|---|---|
| The configuration | `$XDG_CONFIG_HOME/hocus-owl/config.toml` |
| An account's store | `$XDG_DATA_HOME/hocus-owl/<account id>/`: `store.sqlite`, `blobs/`, `tmp/` |
| The writer's lock | `$XDG_DATA_HOME/hocus-owl/daemon.lock` (holds its PID) |
| The socket | `$XDG_RUNTIME_DIR/hocus-owl/daemon.sock` |
| Secrets | the Secret Service, one item per account |

All written by the background process only; folders `0700`, files `0600`
(decision 0004: no encryption beyond the user's disk); no `/tmp`
fallback without `XDG_RUNTIME_DIR`. **Account ids** are readable and
permanent: the name at creation, slugged (`travail`, as the mockup's path
shows), `-2` if taken; renaming never moves the folder.

## 3. The store

### The rules

1. **A raw message is a file named by the SHA-256 of its bytes**, zstd
   level 3, at `blobs/<first two hex>/<sha>.zst`, the bytes exactly as
   the server sent them (CONT-29); a message seen twice is stored once
   (SYNC-10).
2. **The order of a write** (spike 10, proven at each of its eight
   steps): temp file in `tmp/`, fsync, rename into `blobs/`, fsync of the
   folder, then the SQLite row in a transaction.
3. **SQLite in WAL mode, `synchronous=FULL`**, one file per account
   (principle 9). A checkpoint (HIGHESTMODSEQ, UIDNEXT) commits in the
   same transaction as the data it covers (SYNC-33).
4. **On the first `SQLITE_FULL` or I/O error the account pauses**: no
   more blobs for it, its state says "paused: disk full", until space is
   back above the reserve (default 500 MB, kept for drafts and the
   journal, SYNC-08). Spike 10: carrying on left 394 orphans for 400
   messages.
5. **Recovery at start, in the writer, before any write**: `tmp/`
   emptied; files no row names swept, except those the fetch log names.
   The sweep never runs beside a write (spike 10).
6. **Every read of a blob checks its hash**; a mismatch marks the message
   damaged, never served. Hashing every blob at each start, as the spike
   did, would read 21 GB on the mockup's account: the full check runs on
   demand (`hocus-owl check`) and in tests.
7. **Absence is never deletion** (SYNC-01, CONT-31): a message gone from
   the server is kept, searchable, marked; nothing deletes a named blob.
8. **Identity is not a header** (principle 3): `X-GM-MSGID` on Gmail,
   else (mailbox, UIDVALIDITY, UID) plus the hash (CONT-30).
9. **The store holds what the server said; the journal what was asked**
   (section 6). Readers show the first with the second applied. The sync
   never overwrites a wish, and a wish never poses as a server state.

**The fetch log** (for Sprint 3's budgeted copy): spike 8 found that the
day's downloaded bytes must be counted from a durable log, not from a
state saved now and then. Table `fetches`: one row per message fetched
(mailbox, UIDVALIDITY, UID, size, hash, local day), committed once its
blob is durable, before its message row. A blob only the fetch log names
is adopted at the next start, not fetched again. Sprint 2 builds the
table and the sweep's exception; Sprint 3 the copy.

### Schema v1

`PRAGMA user_version` is the schema version.

| Table | Holds |
|---|---|
| `meta` | the account id (a store under the wrong folder refuses to open), `fold_version`, creation time |
| `mailboxes` | name as the server gives it; special-use flag (`\All`, `\Drafts`…; never names, spike 6); UIDVALIDITY, HIGHESTMODSEQ, UIDNEXT |
| `messages` | local id; `gm_msgid`, `gm_thrid` (null off Gmail); blob hash, size; INTERNALDATE, Date header and its source (SYNC-90); Message-ID; subject; sender; state (`present`, `deleted_on_server`, `damaged`); server flags |
| `locations` | (message, mailbox, UID) |
| `labels` | (message, label), Gmail's X-GM-LABELS as the server said |
| `addresses` | (message, role, name, address, normalised address) |
| `attachments` | (message, part, name, type, size, text status: `pending`, `text`, `none`, `too_large`, `bomb`, `worker_died`, `timed_out`) |
| `fetches` | the fetch log |
| `journal` | the gestures (section 6) |
| `changes` | the change feed: a growing `seq` and what changed; readers wake on it |
| `fts_messages`, `fts_attachments` | the search index |

Conversations are `gm_thrid` on Gmail; threading elsewhere and a
`conversations` summary come by migration with the sprints that need them.

**Migrations** are numbered SQL files (`crates/owl-store/migrations/`),
each in its own transaction with `user_version`. A migration only adds
(tables, columns, indexes) and never drops data it does not know
(SYNC-08); removing data needs a decision note. A store newer than the
program is refused, read and write, in plain words. Each migration has a
test: a store at the previous version, with rows, migrated, every row
still there.

### The search index

- **FTS5 in the same file**, so a message and its index entry commit
  together: no catch-up after a crash (decision 0004, spike 9).
- **Contentless** (`content=''`, `contentless_delete=1`), tokenizer
  `unicode61 remove_diacritics 2`; the text lives in the blobs.
- **Two tables**, because a contentless row cannot be partly updated:
  `fts_messages` (subject, from, to/cc, visible body, attachments' names)
  written with the message; `fts_attachments` (extracted text) written
  later, the mail being indexed before its attachments are read (spike 10).
- **One folding for what is indexed and what is searched** (CONT-52,
  spike 9): NFD, combining marks dropped, `œ`→`oe`, `æ`→`ae`, `ß`→`ss`,
  lower case, apostrophes and punctuation as spaces; elided articles
  (`l'`, `qu'`…) dropped from queries. Ported from
  `spikes/store/src/text.rs` after a reread. FTS5 alone misses `oeuvre`
  for `Œuvre`.
- **Only the visible text is indexed** (spike 11): a hidden word finds
  nothing. Deciding what is visible is Sprint 3's, then the renderer's.
- **The index is derived data**: a new folding bumps `fold_version`, and
  an older store rebuilds its index from the blobs. Search runs on Enter
  (decision 0004); Sprint 2 matches words, prefixes and phrases, the query
  language (`from:`, `before:`…) is Sprint 4's.

### Tested by

- Kill -9 of a writer child at each of the eight steps and at random
  moments (step hooks only with the `faults` feature, which only tests
  turn on); "no space left" injected at each step; a real refusal from
  the kernel (`RLIMIT_FSIZE`). Next start: no row without its file, every
  file hashes to its name, orphans swept, fetch-logged blobs kept, the
  account paused at the first refusal; a message and its index entry both
  or neither.
- CONT-52's sentence in NFD found by `ete`, `été`, `oeuvre`, `œuvre`,
  `reunion`, `l'été`, `l’été`, `lundi`. A downgrade refused; each
  migration keeps its rows.

## 4. The background process

`hocus-owl-daemon` is the one writer of the stores, the configuration and
the keyring; later it also syncs and owns the tray and the notifications.

- **One at a time**: an exclusive lock on `daemon.lock`, released by the
  kernel when it dies (never stale), with its PID inside. A second one
  says which PID holds it and exits (SYNC-06).
- **One writer thread per store** owns its SQLite write connection; the
  rest sends it work through a channel and gets an owned answer. Socket
  and network work runs on tokio and never blocks on SQLite or the disk.
- **Start**: read the configuration; open each account's store (migrate,
  recover); bind the socket; serve. A store that cannot open (newer
  schema, wrong id, disk error) puts that account alone in an error state
  with plain words (principle 9).
- **Stop** on SIGTERM, transactions in progress finished (a kill -9 is
  what recovery is for). **No panic on purpose**: errors logged with
  context to stderr through `tracing`; logs hold ids, never content, an
  address, a password or a token (a token is the first 8 hex digits of its
  SHA-256, spike 12). A panic logs its place, never its message; one in
  a long task stops the process with a failure (daily-use.md, section
  3.1).
- **Time**: monotonic for timeouts, backoff and token expiry; UTC
  instants only for what people read (SYNC-90). **Started** by hand or by
  tests now; by the window (Sprint 5) and the session (Sprint 8,
  [daily-use](daily-use.md) section 3) later.

`hocus-owl status` prints each account's id, name, state, messages and
size, or says plainly that no background process runs.

**Tested by**: a second daemon refused, naming the first's PID; a daemon
killed -9 and restarted takes the lock again; one broken store leaves the
other account usable; SIGTERM during a gesture leaves it done or not done.

## 5. The local link

The window, the MCP server and `hocus-owl` reach the background process
at `$XDG_RUNTIME_DIR/hocus-owl/daemon.sock`. They read the stores through
read-only SQLite connections (short transactions, a busy timeout); every
change goes through the link.

- **Who**: the socket's folder is `0700` and the peer's user id is
  checked (`SO_PEERCRED`); nothing more between the user's own
  processes, which can read the store anyway. **Framing**: one JSON object
  a line, at most 1 MiB: the volume is small (lists are read from SQLite),
  `socat` can watch it, and MCP is JSON anyway.
- **Handshake, requests, events**:

  ```json
  → {"hello": {"protocol": 1, "client": "mcp", "agent": "secretaire"}}
  ← {"welcome": {"protocol": 1, "version": "0.1.0", "accounts": [{"id": "travail", "store": "/…/travail/store.sqlite"}]}}
  → {"id": 7, "req": "gesture", "account": "travail", "gesture": {"kind": "archive", "messages": [4512, 4513]}}
  ← {"id": 7, "ok": {"journal": 88}}
  → {"id": 8, "req": "undo", "account": "perso"}
  ← {"id": 8, "error": {"code": "nothing_to_undo", "words": "Nothing to undo in Perso."}}
  ← {"event": "changed", "account": "travail", "seq": 1204}
  ```

  The welcome gives the stores' paths: that is how readers find them.
  Sprint 2's requests: `status`, `gesture`, `undo`, `subscribe` (events
  after a `seq`). Errors carry a stable `code` for programs and plain
  `words` for people (spike 11: an agent reads them and tells its user
  which setting to change).
- **Versioning**: `protocol` is one integer. Adding a request, a field or
  an event keeps it (unknown fields ignored, an unknown request answered
  `unknown_request`); anything else bumps it. The process refuses another
  number in plain words ("the background process is another version of
  hocus-owl; restart it"). The programs ship together, so a mismatch means
  an upgrade while an old process runs: it replaces itself (Sprint 8,
  [daily-use](daily-use.md) section 3.4).
- **Changes are pushed**: after each commit readers would see, `changed`
  with the new `seq` and what moved since (`kinds`: `rows`, `flags`,
  `content`); while a copy brings bodies, `content` alone comes once a
  second at most ([smoothness](smoothness.md) section 1.3). The spike's
  100 ms polling goes; the window and the MCP's `wait_for_changes` wake
  on it.

**Tested by**: the handshake; another protocol or user id, or an
over-long line, refused without harm to other clients; a subscriber woken
within 100 ms of a commit; two clients' gestures in one journal.

## 6. The journal of gestures

Every change a person or an agent asks for (read, unread, archive, back
to the inbox, labels, later, important, drafts: decision 0005's list) is
recorded before anything happens (principle 4) and carries its own undo
(spike 11).

**A record holds**: its number; when (UTC); the account; **who**
(`user` or `agent:NAME`) and from where (`window`, `mcp`, `cli`); the
kind and arguments; the **targets by stable identity** (`X-GM-MSGID` or
local id, never a UID recorded earlier, SYNC-41); its **undo** (each
target's touched attributes as they were, or the draft to remove); its
state; its step, for gestures of several steps (SYNC-06); an upload
marker for anything appended (SYNC-14, Sprint 7); the server's answer;
attempts.

**States**, an enum: `recorded` → `waiting` (readers show it, not yet
sent) → `sending` → `done`; or `refused` (with the server's words); or
`undone`. At most one command in flight per record; an ambiguous outcome
is settled by reading the server, never by sending again (Sprint 6).

**Undo**:

- Annuler (or `z`) undoes the account's last record not undone, whoever
  made it, and names them: "Undone: archive by secretaire".
- A record still `waiting` is simply cancelled: nothing reaches Gmail.
- A `done` record is undone by a new record that restores, as deltas,
  only the attributes the gesture changed and only where it changed them:
  archiving a mail already archived does not unarchive it, and what the
  phone changed since is kept (S28, S29).
- A batch is one record: ten mails, one undo.

**Rights and limits** are checked by the background process for every
agent's record, not only by the MCP server: the account's "do" right,
at most 200 conversations a call, 600 gestures a minute per agent
(decision 0005), refused in plain words. No gesture kind sends or deletes,
so an agent's send or delete cannot even be recorded.

**After a crash**, records not `done` resume at their last committed
step, nothing applied twice.

Sprint 2 builds all this with two kinds (read/unread, archive/back to the
inbox), on the store's view only; sending to Gmail is Sprint 6's. Records
are kept for diagnosis, never shown as a list (needs §6.2).

**Tested by**: archive then undo restores the before state; a change in
between survives the undo; an undone `waiting` record leaves nothing to
send; a writer killed between record and apply resumes once; an agent
without "tidy", or with 201 conversations, refused in plain words.

## 7. Accounts and secrets

`$XDG_CONFIG_HOME/hocus-owl/config.toml`, TOML. Only the background
process writes it (temp, fsync, rename), on the window's requests from
Sprint 5; nobody needs to edit it (no terminal setup), but one may. Read
at start and on SIGHUP; followed live from Sprint 5.

```toml
version = 1

[agents]
on = true                  # "Les agents (MCP)": off stops every agent at once

[window]
appearance = "desktop"     # "Apparence": desktop | light | dark (Sprint 12)

[[account]]
id = "travail"             # permanent: the store's folder
name = "Travail"
address = "ada@example.com"
colour = "#3b6ea8"
presence = "notify"        # notify | window | on-demand (S3, S32)
provider = "gmail"         # gmail | imap
sign-in = "goa"            # goa | app-password
goa-account = "account_1700000000_0"
agents-read = "nothing"    # all | all-but-set-apart | nothing
agents-do = "read"         # read | drafts | tidy
```

- Every setting and its default is listed once, in
  `crates/owl-config/defaults.toml`, and the code's defaults are tested
  against it. A new account's agents read nothing until the user chooses
  (the window asks, Sprint 5).
- Gmail identities compare with the local part's dots removed, lower
  case: GOA keeps the address as typed (spike 12).
- An invalid file is never overwritten: the process names the wrong line
  and keeps the last good configuration.
- A change is made in the file as it is then, read again first: what a
  person wrote there since (settings, comments, order) stays, and is
  taken with it (toml_edit).

**Secrets** go through oo7, one Secret Service item per account
(principle 9; attributes `application = hocus-owl`, `account = <id>`,
`kind = app-password`; replacing one with the same attributes keeps one,
spike 12). With GNOME's accounts nothing is stored: each connection asks
GOA for a token, held in memory only. Without a Secret Service an account
cannot use an app password, and the window will say why: no plain-file
fallback.

- **The sign-in interface** gives, for an account, credentials (an OAuth2
  token with its expiry on the monotonic clock, or a user and an app
  password), or: *needs sign-in* (refused or revoked: network work stops,
  local work goes on, the user is asked once; SYNC-70, S4), *unavailable*
  (keyring locked, GOA absent), *try later*. Sprint 2 implements it for
  app passwords and a test double; Sprint 3 for GOA (`GetAccessToken` on
  `OAuth2Based`, after checking Mail is on, spike 12).

**Tested by**: defaults against `defaults.toml`; an invalid file kept;
the dots rule; an app password stored, read, replaced and removed on the
bench's private keyring; a revoked secret gives *needs sign-in*.

## 8. The test bench

`owl-bench`, for every crate's tests. A test that asks gets:

- **A sandbox**: fresh `HOME` and `XDG_*` folders, a short
  `XDG_RUNTIME_DIR` under `/tmp` (socket paths stop at 108 bytes), no
  session D-Bus, `TZ=UTC`, `LANG=C.UTF-8`; and on demand **a private
  keyring**: its own `dbus-daemon` and unlocked `gnome-keyring-daemon`,
  the harness refusing any other bus (spike 12).
- **A private Dovecot**, unprivileged, on `127.0.0.1` at a free port, its
  configuration, user and mail in the sandbox (as spike 8 ran it):
  CONDSTORE, QRESYNC, IDLE, UIDPLUS, MOVE, SPECIAL-USE; QRESYNC hidden on
  demand, to behave like Gmail (spike 6). Mail is seeded and "the phone"
  acts (flags, moves, expunges) through `doveadm`, so the bench needs no
  IMAP client. Its configuration is written for Dovecot 2.3 (Ubuntu's, in
  CI) or 2.4 (Debian testing's), from its version.
- **A fault proxy of our own**, in the test's process, between client and
  Dovecot. It cuts a connection now; **cuts after the server has answered
  a command, before the tagged answer reaches the client** (SYNC-14: done,
  but the client cannot know); drops a command before the server sees it;
  delays each direction; freezes a connection open and silent (SYNC-60);
  refuses new connections, or more than N (SYNC-51); cuts after a byte
  budget (SYNC-50). Not toxiproxy: it sees bytes, not IMAP's tagged
  answers, and would be one more program to install in CI.
- **Rules**: processes it started are stopped by PID, at the end and if
  the test dies (parent-death signal), never by name; fixtures are ours,
  addresses in `example.com` and `.example`, a `SOURCE` file per folder,
  never real mail; a test fails, never skips, when a program it needs is
  missing, and names it.

**The Gmail test account**, for what only Gmail does: its tests are
`#[ignore]`d, run on purpose with `OWL_TEST_GMAIL=<the test account's
address>`, and excluded from CI's profile. The token comes from the
session's GOA for exactly that identity, in memory. From Sprint 3, when
an IMAP client exists, the harness also refuses an account without the
label `hocus-owl-test-account`, so a real account cannot be used by
mistake. Sprint 2 builds the gate; the first Gmail test is Sprint 3's.

**Tested by** the bench's own tests: Dovecot starts, takes seeded mail,
stops leaving no process; each fault seen through a raw IMAP exchange
(a MOVE done on the server, its OK never reaching the client); the
keyring guard refuses a foreign bus; no Gmail test in `--profile ci`.

## 9. CI and the repository's habits

Hocuspanda's habits, where they fit (`CLAUDE.md` says them for agents):
Rust pinned by `rust-toolchain.toml` (1.99.1, the spikes'), edition 2024;
dependencies declared once in `[workspace.dependencies]`, `--locked` in
CI; the spikes outside the workspace. `deny.toml` allows the permissive
licences, and MPL-2.0 or LGPL only for crates named one by one, used
unmodified (decision 0003; none yet); never code copied or translated
from GPL or MPL projects. One `tests/main.rs` per crate, run by nextest
(`[profile.ci]`: `fail-fast = false`, `retries = 0`; a chance failure gets
an issue and a root fix, never a rerun); `cargo programs` builds the
binaries tests start, and a test fails when one is missing or stale.
Branches: `sprint/2` from `main`, lots on `<type>/<name>` merged into it,
one pull request to `main`. Commits in English, `area: what changes`, no
attribution trailers.

**One CI job** on `ubuntu-24.04`, on pushes to `main` and `sprint/**` and
on pull requests to `main` not from a sprint branch (whose head ran
already): install Dovecot, D-Bus, gnome-keyring; `fmt --check`, `clippy
-D warnings`, `cargo deny check`, `cargo machete`, `cargo programs`,
`nextest --profile ci`. Changes only to `docs/`, `mockups/`, `spikes/` or
Markdown run nothing; a newer push cancels the running one; the cache is
saved by `main` and sprint branches only; no schedule, no matrix. About
10 minutes cold, 4–6 warm: a few hundred runs a month. If the suite
outgrows that, Hocuspanda's per-change test selection comes back.

## 10. Left for later, on purpose

| What | When |
|---|---|
| The IMAP client (async-imap or imap-next), the copy and its budget, IDLE, GOA's implementation, modified UTF-7, threading off Gmail | Sprint 3 |
| The query language, the MCP server and its read rights, set apart (S33), `hocus-owl-extract` | Sprint 4 |
| The window, the reader, the tray, notifications, the words catalogue (French, English), the configuration followed live, account requests on the link | Sprint 5 |
| Sending gestures to Gmail, later, important, the other gesture kinds | Sprint 6 |
| Drafts (APPEND, then `UID MOVE` of the old version to `\Trash`, never `\Deleted` + `EXPUNGE`: spike 7), SMTP, an SMTP server in the bench | Sprint 7 |
| The package, starting with the session, an old background process after an upgrade, pruning the journal and the change feed | Sprint 8: [daily-use](daily-use.md) sections 2, 3 and 11 |
| Our own OAuth client | someday, maybe: [opening](opening.md) section 9.1 (out of Sprint 9, 2026-11-27) |
| The keyring through Flatpak's portal | someday, maybe: [opening](opening.md) section 9.2 (out of Sprint 9, 2026-11-27) |
| Encryption at rest (declined, decision 0004); export to Maildir or mbox | not planned |

## Choices to confirm

Two programs rather than one binary (the window and Blitz stay out of the
background process and the MCP server); account ids from the name; only
the background process writes the configuration; agents read nothing in
a new account until the user chooses; no plain-file fallback for secrets;
our own fault proxy rather than toxiproxy; hashes checked on every read
and in full on demand, not at each start.
