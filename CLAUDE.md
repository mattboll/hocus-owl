# CLAUDE.md

Guidance for AI agents (Claude Code and others) working in this repository.

## Project

hocus-owl: a mail client for Linux, in Rust, for Gmail accounts first. A
background process keeps a full local copy of each account and is the one
writer of it; an iced window and an MCP server for the user's own agents
read the copy and ask that process for every change. MIT.

Read, in this order: [README.md](README.md), [docs/needs.md](docs/needs.md)
(sections 3 and 6: the constraints and the safety rules),
[docs/roadmap.md](docs/roadmap.md), the [decisions](docs/decisions/), and
the spec of the sprint you work on ([docs/spec/](docs/spec/)). The
pitfall catalogues ([sync](docs/pitfalls-sync.md),
[content](docs/pitfalls-content.md)) are long: search them for the ids
(SYNC-NN, CONT-NN) the spec cites.

## How we work

- **Nothing is coded before its spec is approved** (and its mockup, for
  anything visible). When the code and the approved spec disagree, the
  spec wins; when the spec is unclear, ask, do not guess.
- Work goes sprint by sprint, in the roadmap's order. A sprint is done
  when the maintainer accepted it, not when the tests pass.
- Code from `spikes/` is throwaway: reread it, port only what holds up,
  and say so in the pull request.

## Hard rules

- **Mail safety** (docs/needs.md §6): never delete on a server, never
  empty a folder (one exception: a draft the user discards); never send
  without the user's own gesture; agents never send and never delete;
  read-only before anything changes; every change is a journal record,
  written before it is sent, with its undo.
- **One writer.** Only `hocus-owl-daemon` writes a store, the
  configuration or the keyring. Everything else reads the store and asks
  it over the socket. Absence on a server is never a deletion here.
- **The real accounts are the maintainer's mail.** Code that talks to
  Gmail is tried on the test account first, then read-only on a real
  one. Tests never use a real account.
- **The event loop** (tokio) never blocks: SQLite and disk work run on
  the store's writer thread or `spawn_blocking`; results come back owned,
  through channels.
- **Time**: monotonic for timeouts, backoff and expiry; wall-clock only
  for what people read.
- **No panics in the background process.** Handle errors; log them with
  context. Logs never hold a message's content, an address, a password or
  a token.
- **Licences**: permissive dependencies only; MPL-2.0 and LGPL only for
  crates named in `deny.toml`, used unmodified (decision 0003); `cargo
  deny` must pass. Never copy or translate code from GPL or MPL projects
  (Thunderbird, Geary, notmuch, Dovecot's LGPL parts…): read to learn
  only.
- **Do not touch the developer's session.** Tests run in a sandbox:
  fresh `HOME`, `XDG_*` folders, a short `XDG_RUNTIME_DIR`, no session
  D-Bus, a private keyring. Never read or write the real keyring, GNOME's
  accounts (except the Gmail tests run on purpose, below), the real
  configuration, or the mail folders of other clients. Stop processes by
  exact PID, never with `pkill -f` or a pattern; never signal a process
  you did not start.
- **Fixtures** are written by us, addresses in `example.com` and
  `.example`, with a `SOURCE` file per folder. Never commit real mail.
- **Deleting files**: name every path; no globs or variables in `rm`.

## Workflow

- Each sprint has a branch `sprint/<N>` from `main`. A lot of related
  tickets goes on `<type>/<short-name>` from the sprint branch, runs the
  tests of what it changes, and is merged into the sprint branch without
  a pull request. At the sprint's end, one pull request to `main` says
  `Closes #N` for each ticket and how it was tested.
- A fix outside a sprint: one branch from `main`, one pull request.
- Commit messages in English, `area: what changes`. **No attribution
  trailers** (`Co-Authored-By`, `Claude-Session`, "Generated with…") in
  commits or pull requests.
- Code, comments, docs, issues and pull requests in English. The words
  the window shows come from a catalogue, in French and English (Sprint 5).
- CI minutes are limited (private repository): do not push to trigger CI
  for nothing; run the checks locally first.

## Style

- Small crates with clear boundaries: `owl-store` knows no socket and no
  IMAP; `owl-link` no SQLite; only `owl-daemon` writes.
- Comments explain why, not what.
- Explicit state machines (enums) over flags: journal records, account
  states, sign-in outcomes.
- `unsafe` only at FFI boundaries, each block with a `// SAFETY:` comment.
- Every dependency's version is declared once, in the root `Cargo.toml`'s
  `[workspace.dependencies]`; a crate takes it with `workspace = true`.
- The name people read is **Hocus Owl** (`owl_types::NAME`; written as
  is in the catalogue and in the English words of the programs).
  `hocus-owl` stays wherever a person types it or a machine keeps it: the
  command and the programs, the folders, the keyring's attribute, the
  unit, the window's app id, the tray item's id, the desktop files' and
  icons' file names, `--version` (opening.md section 1).

## Commands

```sh
cargo build                                   # everything
cargo programs                                # the binaries tests start (an alias)
cargo nextest run --workspace                 # the tests
cargo nextest run -p owl-store crash::        # one test file's
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
cargo deny check                              # licences and advisories
cargo machete                                 # dependencies no source uses
```

The store's step hooks (a kill or "no space left" at each step of a
message's write, and between a gesture's record and its showing) exist
only with `owl-store`'s `faults` feature, which the store's and the
copy's tests turn on. `owl-sync`'s `test-clock` feature (for its tests)
gives the copy a clock kept in a file, which jumps where the copy waits
for its budget: days of budget pass at once, across the kills of S30's
tests. `owl-imap`'s `raw` feature (`ReadSession::raw`: any command line,
only the guard between it and the server) is for its own tests, which
show what the guard never writes. Cargo unifies features over what one
command builds: the full suite's build (`--workspace`) compiles all three
into the programs it builds too; they add code only, which the programs
never call.

The gesture path (triage.md): the window's or an agent's request on the
link (`gesture`, `opened`, `undo`, `retry`, `drop`; `trash` and `untrash`
the user's alone), then the daemon's writer records it in the store's
journal (`Store::record`: its targets, each message's attributes as they
were, the agent's `agents-do` right and pace checked in the same
transaction, never on a set-apart conversation) and rings the sender,
which alone sends it. The store shows a record at once (`Store::view`,
and the search's waiting view: `is:`, `in:inbox`, the Trash); undo
writes a new record from what is still ours. Its tests: owl-store's
`gestures::`, `later::`, `erase::`, `important::`; the daemon's
`gestures::`; owl-mcp's `tidy::` (the nine tidying tools); the window's
`triage::` and `later::`.

Gestures reach a server only through `owl-imap`'s `GestureSession`
(`connect_gestures`), used by the sender alone: its connection's guard
reads each changing command's arguments, in every build, and refuses
any form section 12 of docs/spec/triage.md does not name (a refusal is a
bug: the account in `error`). The copy's connection keeps the read-only
guard. `hocus-owl status --wire` counts the verbs each sent and refused.

The sender (`owl_sync::Sender`, triage.md section 3) sends each account's
records in order over that session: the server read first, deltas in
chunks of 500, each step committed (`Store::step_done`), the answers
written as the server's word (`Store::settle_answered`), a cut leaving
the record `checking`. It runs on the runner's *watch* connection (a
gesture session: `DONE`, the records, IDLE), or on *work*'s when the
account holds one connection; the writer rings its `Outbox` after each
gesture, undo, opening and retry. The names hocus-owl owns (archive
folder, Plus tard's root, the mark) reach it through `Runner::owning`,
followed without a restart. Its tests are `owl-sync`'s `sending::`
(`proxy.answer_no_where(command, holding, words, n)` refuses one line of
a command, `dovecot.message_id(mailbox, uid)` finds a plain server's
mail after a move; the bench's Dovecot has `Archive` as `\Archive`);
`sending::sync_06…` kill a child at each step (`Step::GestureStep`).

A crate's integration tests are one program, `tests/main.rs`, each test
file a module of it: a test is named `FILE::TEST`; select by name, never
with `--test FILE`. Run them with nextest (each test in its own process),
not `cargo test`. Tests run with `TZ=UTC` and `LANG=C.UTF-8`
(`.cargo/config.toml`). A test fails, never skips, when a program it
needs is missing (ours: `cargo programs`; the system's: Dovecot,
`dbus-daemon`, `gnome-keyring-daemon`). A test that fails by chance gets
an issue and a root fix, never a rerun. Before a merge, each new test
runs in a row under load, on eight cores (`taskset -c 0-7`): 20 times
(`--stress-count 20`) when it depends on time or concurrency (a timeout,
a clock, a kill, a cut, IDLE, several connections or processes), 5 times
otherwise. While working, run the tests of the crates you change; the
full suite runs once, at the end of a lot.

The test bench (`crates/owl-bench`) starts, per test, a private Dovecot,
a fault-injecting proxy and a private keyring. A test's own process runs
in the developer's environment: code under test reads the sandbox's
variables (`Sandbox::var`, `Paths::from_lookup`), never the process's,
and reaches D-Bus only through `owl_bench::connect`, which refuses any
bus the bench did not start. Start helpers from the test's own thread
(their parent-death signal follows it).

`Sandbox::dovecot()` runs Dovecot unprivileged on 127.0.0.1 at a free
port (user `owl`, password `owl-bench`), its files in the sandbox, with a
2.3 or 2.4 configuration chosen from `dovecot --version`;
`dovecot_with(DovecotSetup { hide_qresync: true, ..Default::default() })`
hides QRESYNC as Gmail does; `hide_move` and `hide_uidplus` play the
plain servers without MOVE or UIDPLUS (the capability only: Dovecot
still takes `MOVE` and answers `COPYUID`, so check the proxy's
`commands()`, or `answer_no` the verb). Mail is seeded and "the phone"
acts through `doveadm` (`seed_fixture("INBOX", "three")`,
`phone().flag(…)`, `phone().label(…)`, `uids`, `flags`);
fixtures live in `crates/owl-bench/fixtures/<name>/`, each with its
`SOURCE`. `Proxy::start(dovecot.addr())` puts the fault proxy, in the
test's process, between client and server; the test scripts it (`cut`,
`cut_after_answer("UID MOVE")`, `drop_command`, `delay`, `freeze`,
`refuse`, `limit`, `cut_after_bytes`, `hide_in_answers`) and reads what
it did (`record`, `wait_for`, `commands`). A cue lets "the phone" act
between two commands of a gesture: `proxy.hold("UID STORE",
"X-GM-LABELS")` makes the next such command wait before the server,
`proxy.held()` waits for it, the phone acts, `proxy.release()`.

Gmail without a Gmail server (copy.md section 13): `gmail_dovecot()`
hides QRESYNC and adds All Mail as a virtual mailbox (`ALL_MAIL`), and
`Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French).tokens(…))`
puts the Gmail layer between the proxy's faults: `X-GM-EXT-1`,
`UTF8=ACCEPT` (the layer's own, whatever Dovecot's version), the special
mailboxes by their localised names, `X-GM-MSGID` from Dovecot's
GUID (`dovecot.msgid(mailbox, uid)`), `X-GM-THRID` from
`proxy.gmail_layer().thread(…)`, `X-GM-LABELS` from the keywords "the
phone" sets and the mailbox, `AUTHENTICATE XOAUTH2` against the tokens,
and on demand `hide_all_mail`, `refuse_logins`, `limit_next`. Its writes
(triage.md section 14): in All Mail, `UID STORE ±X-GM-LABELS` with
`UNCHANGEDSINCE` and `[MODIFIED]`, a label being a keyword
(`label_keyword("Plus tard/2026-12-03")`, any text) and `\Inbox` the
message's place in INBOX (removed: moved to Archive); `UID MOVE` to Trash
strips the labels, `COPYUID` naming All Mail's UIDs; from Trash to All
Mail it archives. Not Gmail's: a message entering or leaving INBOX gets a
new All Mail UID (the client hears `EXPUNGE`, `EXISTS`); the layer still
takes the former UID in `UID FETCH`, `STORE` and `MOVE`. Find messages by
`X-GM-MSGID` (`dovecot.msgid`), not by an All Mail UID kept across such a
change. Its drafts (writing.md section 14): an `APPEND` to Drafts is
`\Draft` in All Mail, answered `[APPENDUID v uid] (Success)`, and joins
the thread of the mail its `In-Reply-To`/`References` name (until then
the layer's answers to other connections wait); `UID SEARCH X-GM-RAW
"rfc822msgid:<id>"`; `EXPUNGE`, `UID EXPUNGE` and `CLOSE` in Drafts answer
OK and leave the draft, `\Deleted`; `APPENDLIMIT=35651584` after login;
"the phone" replaces a draft as Gmail's web page does
(`proxy.gmail_layer().replace_draft(&dovecot, uid, bytes)`: a new
`X-GM-MSGID` in the same thread, the old one expunged).
`FakeGoa::start(&bus, [GoaAccount::google(id, identity)])` serves
`org.gnome.OnlineAccounts` on a private bus only (`set_mail_disabled`,
`set_attention_needed`, `revoke`, `sign_in_again`, `remove`); its
`tokens()` are the layer's.

SMTP (writing.md section 14): `Smtp::start(SmtpSetup { tokens, .. })`
is a scripted responder of ours on 127.0.0.1, TLS from the first byte
(`SmtpTls::Implicit`, or `StartTls`) with a certificate of its own
(`certificate_der()`, for `localhost` and
`127.0.0.1`), `SIZE` (`GMAIL_SIZE` by default), `AUTH XOAUTH2` against
the tokens and `AUTH PLAIN` as `owl`/`owl-bench`; it delivers nowhere.
`Smtp::gmail(setup, &proxy, &dovecot)` files each message it keeps into
Sent, `\Seen`, threaded through the proxy's Gmail layer (Gmail's own
copy); `Smtp::filing(setup, &dovecot)` files it without the layer (a
plain server that keeps its own too); `Smtp::start` keeps none (a plain
server). The test scripts each step (`Step::Greeting`, `Ehlo`,
`StartTls`, `Auth`, `Mail`, `Rcpt`, `Data`, `Dot`; a multi-line answer
is one `Answer` with `\r\n` inside)
with `smtp.script(step, Act::Answer("451 4.3.0 …"))`, `Act::Delay`,
`Act::Cut`, and at the final dot `Act::CutKept` (kept, unanswered:
SYNC-20); `script_where(step, "bob@example.org", act)` for the session
whose lines hold those words; and reads `lines()` (each with its answer,
an `AUTH`'s secret never), `messages()` (envelope, bytes, `Fate`, the
UID `filed` in Sent), `wait_for`. `Proxy::smtp(smtp.addr())` puts the
fault proxy in front, reading nothing of SMTP: its byte and connection
faults only. `dovecot.header(mailbox, uid, "Bcc")` reads what a copy in
Sent kept; `proxy.answer_no("APPEND", …)` answers before the literal,
which then never comes.

Sending (writing.md sections 6 and 12, opening.md section 3.2) is
`owl-smtp`: `connect(&Server, &Credentials, Submission, &Wire)` opens one
session for one outbox record (TLS from the first byte, `Server::gmail()`,
`Server::tls`, or after `STARTTLS`, `Server::starttls`; `Server::at(host,
port)` picks STARTTLS on 587; `.trusting(der)` or
`.standing_in(addr, der)` in tests; `AUTH XOAUTH2` or `PLAIN`, only as
`EHLO` offers it, else `Kind::NoMechanism`; a 587 without STARTTLS is
`Kind::NoStartTls`, nothing after `EHLO`; `Error::trouble` names what a
server that answered lacks, `owl_types::SendTrouble`), lettre's
`AsyncSmtpConnection` over our own stream (the STARTTLS handshake ours,
under lettre), its steps driven one by one
(`mail`, `rcpt`, `data`, `message`, `quit`; `raw` for its own tests). Its
guard (`owl_smtp::guard`) reads every line and answer against the
`Submission` (from, recipients, size, blob hash): a refused line is never
written, the error `is_bug()`, counted as `SMTP <VERB>` in the account's
`Wire` (now `owl_types::Wire`); `Error::after_dot` tells a failure after
the final dot (SYNC-20). `probe(&Server, &Wire)` tries a server before
it shows or is kept (opening.md section 3.3): greeting, TLS, `EHLO`,
`QUIT`, its guard with no record (`Guard::probing`: no `AUTH`, no
transaction), what it offers (`Offered`: `PLAIN`, `SIZE`). Its tests:
`owl-smtp`'s `guard::` (the table) and `session::` (on the bench's
responder). The gesture session's one
`APPEND` is a sent message's copy to a plain server's Sent (writing.md
section 12's form): `sent()` (its `\Sent`, else by `SENT_NAMES`, never
created), `copies_to_sent()` (the guard lets it through from then on),
`append_sent(bytes)`, `find_in_sent(message_id)`; its tests are
owl-imap's `guard::a_gesture_guard_lets_a_sent_copy…` and
`gestures::on_dovecot_a_sent_copy…`. What owl-imap and owl-smtp share below
their protocols is `owl-net`: the process's TLS configuration (the
system's certificates read once), a TLS failure's class, `Heard` (when
bytes last moved) and the XOAUTH2 string. The problem codes every side
matches are `owl_types::code` (`owl_link::code`).

The outbox's sender (writing.md section 6) is the runner's, for an
account given a submission server (`Runner::submitting(server, post)`:
Gmail's, or a plain account's `smtp`; `owl-sync`'s `runner/posting.rs`
and `post.rs`): an
entry held `Schedule::hold` (10 s) from when it first sees it, then each
`queued` one submitted alone with the opener's credentials (the
account's `user` when set) and wire,
`submitting` once signed in. Where the server files the copy
(`SentCopy::ServerSaves`: Gmail, a plain server seen doing it),
`accepted` and `checking` are looked for by *work* between two steps,
never on a connection of its own, in All Mail (`X-GM-RAW
"rfc822msgid:"`) or a plain server's Sent (`HEADER Message-ID`);
`not_found` after `check_for`. Where the account appends it (`Pending`),
the gestures' sender appends it once `accepted` (`send/copies.rs`, on the
gesture session): `appending` committed first and searched for after a
cut (SYNC-14), a refusal leaving the mail sent and the copy tried again
after the account's backoff (SYNC-22); there `unknown` asks the user at
once. Who files is found out (meta `sent_copy`, SYNC-11): while unknown,
Sent is searched before the first APPEND, and the server's copy found
there makes the account `ServerSaves` with nothing appended
(`Store::server_filed`); after an APPEND, one copy makes it
`ClientSaves` (no search first from then on), two `ServerSaves`.
Never sent again but by the user's Renvoyer. The daemon's writer rings
the `Post` when the change feed names an outbox entry. A server that
answers without what sending needs (no TLS, no `PLAIN`, its certificate
refused) is `Runner::send_trouble` until a session signs in, its entries
waiting `queued`; the daemon makes it a warning of the account's `sync`
(`smtp_no_tls`, `smtp_no_plain`, `smtp_certificate`), which the window
says in a banner ("Modifier les serveurs") and on the bar.
`OWL_TEST_SMTP=127.0.0.1:PORT` with `OWL_TEST_SMTP_CERT=FILE` (DER) sends
every account to the tests' responder, its TLS the account's server's (a
plain account's `smtp-tls`: `implicit`, `starttls`, or, left empty,
STARTTLS on 587); under `OWL_TEST_IMAP` without it, nothing is submitted,
and nothing is probed. Its tests: `owl-sync`'s `outbox::` (`outbox::child`
killed after each move, `Step::OutboxMoved`, which counts a copy's
`appending` too; `outbox::plain…` on a plain Dovecot with the responder
on 587), the daemon's `outbox::`.

The link's drafts and outbox (writing.md section 12, the daemon's
`src/drafts.rs`; drafts stay local, MVP): `draft_open` (a `draft` again,
the conversation's own, or a new one whose fields `owl-compose` resolves
from the message answered, a forward's files copied in), `draft_save`,
`draft_attach` (a path the user's program names, read whole, 25 MB at
most), `draft_detach`, `draft_close`; `draft_discard`, `send` and
`outbox`'s Renvoyer on a `window` hello only, and no draft request at all
on an `mcp` one. `send` builds the bytes (a plain account's copy with
its `Bcc:` beside them) and holds the entry in one writer job (a plain
account without `smtp`: `no_smtp`); `undo` from the user's programs cancels the
newest send still held first (`UndoAnswer::entry`, `undone: 0`). A draft
never on the server is discarded by a record `done` at once, so nothing
waits behind it (#112). The writer's events are one channel
(`Writer::events`): `gesture`, then `draft`, then `outbox`, each when it
changed. Its tests: the daemon's `drafts::` (on the Gmail bench with the
responder, and a plain account on Dovecot with the responder on 587).

For the copy's tests: `dovecot.append(mailbox, &[(bytes, date)])` seeds
thousands of messages with their INTERNALDATE in one connection,
`dovecot.snapshot()` reads every HIGHESTMODSEQ and flag (both must be
unchanged after a copy), and `proxy.commands()` lists the commands
clients wrote with the bytes each was answered with. The copy's rate on
the bench, on purpose:

```sh
cargo nextest run -p owl-sync copy_speed --run-ignored only --no-capture
```

The search (`Store::query`/`Reader::query`, search-mcp.md sections 2–3)
runs an `owl-query` query for an `Audience`; its budget on spike 9's
corpus (`OWL_BUDGET_MESSAGES`, 150,000 by default), on purpose:

```sh
taskset -c 0-3 cargo nextest run -p owl-store search::budget --run-ignored only --no-capture
```

Reading goes through the link (search-mcp.md sections 3, 5, 6):
`accounts`, `search`, `conversation`, `attachments`, `attachment_text`,
`changes`, and `set_agents_rights` (the read right, written by the
background process). The audience is the hello's: an `mcp` hello's agent
sees what the account's `agents-read` lets it, under `[agents] on` and 300
reading calls a minute per agent name; `window` and `cli` see everything.
The answers are the MCP tools' JSON (`owl_link::reading`); their tests,
the daemon's `reading::`, seed stores with `owl_sync::whole` and set the
set-apart verdicts in SQL.

Set apart (search-mcp.md section 7): each message's verdict
(`owl_sync::apart`, owl-apart's rules) commits with its index entry, an
attachment text's with that text; each conversation's state (migration
0005, kept by triggers: `apart_conversations`, and carried on each of its
messages as `conversation_apart`, set apart by hand included) is masked
at query time by the account's `set-apart-*` settings
(`owl_sync::apart::audience`, read at each request). A text that trips a
rule on its way to an agent sets its message apart there and then
(`owl_sync::apart::outgoing`, in the reading requests). Messages stored
before the rules, or checked under older ones, are checked again by the
background process's rescan (`owl_sync::rescan`, run by the daemon's
`src/rescan.rs`: newest first, small steps on the writer, from the start
again after a restart; it logs "every message checked again"). The link's
`set_apart` sets a conversation apart by hand, the user's request alone.
Their tests: owl-store's and owl-sync's `apart::`, the daemon's `apart::`.

The MCP server (search-mcp.md section 5, crate `owl-mcp`, on rmcp) is
`hocus-owl mcp --agent NAME`, on stdin and stdout, its logs on stderr: the
seven reading tools and the nine tidying ones (triage.md section 10, under
the account's `agents-do`), each one request on the link under an `mcp` hello,
its answer one JSON text block, a refusal an `isError` result in the
background process's words. It opens no store and never starts the
background process: without one, each tool says so and the next call
connects again. `wait_for_changes` subscribes to the readable accounts and
wakes on their `changed` events. Its tests (`owl-mcp`'s `mcp::`) drive it
with rmcp's client as a child, over a background process they start;
never run the real `claude` there, nor touch `~/.claude*`. The whole
chain (`owl-mcp`'s `end_to_end::`): two accounts copied from the bench's
Dovecot through the Gmail layer, seeded with `fixtures/secretary` and
S22's client, read by rmcp's client over `hocus-owl mcp`; it ends with
every HIGHESTMODSEQ and flag on Dovecot unchanged and the journals empty.

Keeping up (copy.md section 7) is `owl_sync::Runner`, one per account:
the background process gives it `Control`s and reads its `State`. Its
tests (`owl-sync`'s `runner::`, the catch-ups' `keeping::`) shrink its
`Schedule` so minutes pass in a second, and script the rest:
`proxy.answer_no(command, words, n)` answers `NO` without the server,
`proxy.gmail_layer().close_expired()` ends the sessions whose token ended
as Gmail does, `TestClock::suspend(secs)` plays a suspend and resume, and
each `Command` carries the instant it was sent (`at`). The delay from a
new mail to the store:

```sh
cargo nextest run -p owl-sync new_mail_is_stored --no-capture
```

The tests of the background process and of the MCP server share
`crates/owl-harness`: the bench's sandbox with a configuration, stores
seeded before the daemon runs, the daemon started and stopped by its PID,
clients on its socket.

Tests on the Gmail **test** account are `#[ignore]`d, named `gmail::…`,
take the account from `owl_bench::gmail_test_account()`, and never run in
CI (`[profile.ci]`'s default filter leaves them out). They take its token
from GNOME's accounts on the developer's session bus
(`owl_bench::developer_session_bus()`, their one exception), for that
address only, and refuse an account without the label
`hocus-owl-test-account` (`owl_bench::labelled_test_account`), made by
hand in Gmail's web page. `owl-sync`'s (`tests/gmail.rs`) copy into the
test's sandbox, and keep up on the default schedule (a new mail within
a minute is IDLE's, the delay printed); `owl-mcp`'s `gmail::mcp_reads`
has the background process copy it (on the developer's session bus, for GNOME's accounts
only), then reads it through `hocus-owl mcp`. `owl-sync`'s
`gmail::gestures::` (triage.md section 14) send each gesture with the
sender on mails the phone appends, read each back from a second
connection, and end with the wire's counts free of `EXPUNGE` and `CLOSE`:
a whole conversation, Non lu, Plus tard back in two minutes then its
label removed, the mark, the Trash and back, `UNCHANGEDSINCE`, the phone
archiving while we mark read, the runner sending on its watch
connection. `owl-sync`'s `gmail::sending::` (writing.md section 14, sending
only) run the runner's outbox to `smtp.gmail.com` and send **to the test
account's own address only**: their `only_to_itself` refuses any other
recipient before the outbox is written; each copy is found in All Mail by
`rfc822msgid:`; the cut after the final dot is the fault proxy in front of
Gmail's SMTP (`owl_smtp::Server::through`), holding its answers back.
`owl-sync`'s `gmail::daily::` (daily-use.md section 12) send what a
notification's "Ranger" and "Dans 3 h" record (`Gesture::on_messages`)
and their Annuler (`Store::undo_record`), prune that store a month on and
check it, and play a sign-in refused with a token of their own making
(GNOME's account untouched) while a gesture and a send wait, then sent
once after `Control::SignedInAgain`. Their "phone" (`owl_bench::GmailPhone`, a raw IMAP client)
appends a small mail, sets the test label on it, or archives it, as
copy.md section 13 and triage.md section 14 allow. Run them on purpose
only (about an hour; the gestures alone, `gmail::gestures::`, about ten
minutes):

```sh
OWL_TEST_GMAIL=<the test account's address> cargo nextest run --run-ignored only gmail::
```

The background process reads attachments' text with `hocus-owl-extract`
(crate `owl-extract`, copy.md section 8), started from beside its own
program, one at a time, under spike 10's limits; `cargo programs` builds
it, and its tests run it from there (`owl-extract`'s `worker::`, the
daemon's `extract::`). Spike 10's files are made by `owl_bench::attachments`.

The background process, by hand, always on a sandbox of its own:

```sh
d=$(mktemp -d /tmp/owl-XXXX); mkdir -m 700 "$d/run"
env -i PATH=/usr/bin:/bin HOME=$d XDG_RUNTIME_DIR=$d/run \
    target/debug/hocus-owl-daemon &               # stop it by its PID
env -i PATH=/usr/bin:/bin HOME=$d XDG_RUNTIME_DIR=$d/run target/debug/hocus-owl status
```

It reads its configuration at start and again on SIGHUP, and stops on
SIGTERM once the gestures in progress are done. `hocus-owl check
[ACCOUNT]` hashes every file of the stores (on demand only: it reads them
all). Tests start both programs from `cargo programs`' build with
`Sandbox::ours` (a test fails when one is missing), in the sandbox, and
stop them by PID. After changing a program's sources, run `cargo
programs` before the tests that start it; the full suite's command
(`--workspace`) builds the programs itself.

The package (daily-use.md, section 2) is a `.deb` built by our script
with `dpkg-deb` and `dpkg-shlibdeps`: the release build of the five
programs alone (no test feature), `OWL_VERSION` set to
`<Cargo's>+<UTC time>.g<commit>`, laid out by `packaging/install.sh`
(the five in `/usr/libexec/hocus-owl/`, `/usr/bin/hocus-owl` a link, the
desktop file, the icons, the user unit, the one autostart entry), then
checked by `packaging/deb/check.sh` (files and modes, each program's
`--version`, lintian when installed). Never `dpkg -i` it on the
developer's session: installing is the maintainer's.

```sh
set -o pipefail
CARGO_TARGET_DIR=… ~/github/hocus-panda-tools/capped packaging/deb/build.sh   # prints the .deb
```

Each program finds the others beside the path it read at its start
(`owl_config::program`), never `current_exe()` later. The launcher's
icons in `packaging/icons/` are drawn by the daemon's ignored test
`tray::pixmap::tests::launcher_icons` (run it on purpose after changing
the drawing). `hocus-owl-daemon --session` asks the user's service
manager for `hocus-owl.service` (`StartUnit`) and is the background
process only without one; a second one finding the lock taken ends with
status 3. Run as the unit (`INVOCATION_ID`), the windows it starts are
moved into a scope of their own first. The session's bus closing stops it
as SIGTERM does; a stop drains first (30 s): a record being sent and a
submission signed in finish, nothing new starts (owl-sync's
`Runner::draining`).

After an upgrade (section 3.4, `src/upgrade.rs`) the background process
replaces itself: its program's path compared with the file it runs every
5 s, the five programs settled 2 s, the new `--version` asked; then the
drain (2 minutes at most), the event `upgrading {version}` to every
client, the windows gone (10 s), the open notifications written to
`$XDG_RUNTIME_DIR/hocus-owl/handover.json`, and `execve` of the same path,
the lock's descriptor kept (`OWL_HANDOVER_LOCK`). A window on `upgrading`
saves its draft and runs its program again in its place (`--account
--place [--conversation] [--draft] [--size] [--maximized]`; the
`Desktop`'s `Relaunch` stands for `execve` in tests); an MCP server's
`wait_for_changes` ends. Tests copy the daemon into the sandbox
(`Sandbox::install`), start it saying an old version (`OWL_TEST_VERSION`,
with `OWL_TEST_UPGRADE_FAST` for seconds instead of the spec's times),
replace it as dpkg does (`Sandbox::replace`: a new file renamed over it)
and wait for the same PID to answer the build's version
(`Daemon::upgraded`): the daemon's `upgrade::` and `session::` (a fake
`org.freedesktop.systemd1` on the bench's bus), `notify::an_upgrade…`,
the window's `upgrade::`, owl-mcp's `mcp::an_upgrade…`.

Adding an account is the background process's (copy.md section 11,
window-reading.md section 8): `add_account`, signed in, surveyed, then
the configuration and the keyring written by it alone, the survey kept in
the store's `sync_state`; `start_copy`, the user's go, moves its phase
from `not_started` to `headers` and starts the copy. The window signs in
first (`try_sign_in`, an attempt held in memory) and adds from the
attempt; the request's older form (address and sign-in at once) stays in
the link. A plain server's account (opening.md section 3.3, the daemon's
`src/servers.rs`): `try_sign_in` takes `smtp`, `smtp_tls` (as found) and
`user`, the submission server tried by owl-smtp's probe before the attempt
is held (refused in words, `smtp_silent` or a `SendTrouble`'s name; none
given, the one found from the address, else none); `add_account` keeps
`smtp`, `smtp-tls` and `user`; `set_account`'s `imap`, `smtp`, `user`
("Modifier les serveurs") are tried, IMAP signed in to read only with the
keyring's password, before they are kept, and the sync starts again on
them. An address whose mail is at Microsoft (`outlook.com`, `hotmail.*`,
`live.*`, `msn.com`, an MX at `*.protection.outlook.com`) is refused,
`microsoft`, at `find_server` and `try_sign_in`. The daemon reaches GNOME's accounts and the keyring on
`DBUS_SESSION_BUS_ADDRESS`, so by hand it runs on a sandbox and a bus of
its own, never the session's. `OWL_TEST_IMAP=127.0.0.1:PORT` sends every
account to that server in plaintext (loopback only: the tests' proxy);
the tests are the daemon's `add_account::` and `window::`.

The window's requests (window-reading.md section 14: `try_sign_in` and
`add_account` by attempt, the settings, `remove_account`, `fetch_now`…) are
tested in the daemon's `window::`. `find_server` answers the IMAP server
and the submission server (`smtp`: SRV `_submissions`, then
`_submission`, Gmail's for Gmail and an MX at Google, else the IMAP host's
`smtp.` on 465 then 587; the first that answers). `OWL_TEST_DNS=FILE`
gives it a test's DNS answers instead of the system's (JSON: `{"srv":
{"domain": [{"priority", "weight", "port", "target"}]}, "mx": {"domain":
["host."]}}`; an SRV key is the name whole, `_submissions._tcp.domain`,
or the domain alone for `_imaps._tcp`): tests never ask a real DNS, and
under `OWL_TEST_IMAP` without it, DNS answers nothing. The
window's "Un serveur de courrier" (`sheets/add`, `At::MailServer`) shows
both servers found, "Modifier" (IMAP, SMTP, Identifiant), a provider's
app-password words (`AppPasswords`: Gmail, Fastmail, iCloud); its tests
are the window's `accounts::a_mail_server…` and `read_only::a_plain…`,
its screenshots `shots::opening::the_mail_servers` and
`shots::the_outbox_on_a_plain_server`.

The user's own requests the window sends (search-mcp.md section 9):
`set_agents_rights` (which alone writes `config.toml`), `search` under a
`window` or `cli` hello, `set_apart` and `set_apart_list` (the user's
alone); their tests are the daemon's `user_requests::`. hocus-owl never
runs `claude mcp add` (README.md has the line for the user).

The reader (window-reading.md section 6, crate `owl-reader`) is
`hocus-owl-reader`: Blitz in a process of its own, which first enters user
and network namespaces (where the system refuses, it says so in its
`ready` and runs without), cleans every body (ammonia and the CSS step),
draws it in 512 px tiles, and reports the links it shows (deceptive ones by
`owl-facts`), the characters it hides (counted for display only) and the
body's AccessKit subtree, on its standard input and output. After
cleaning it sorts each HTML mail by what it declares (`engine/sort.rs`,
#174: dark styles, designed on its paper card, else text mail on the pane,
its colours kept at their contrast on white in the dark theme by
`engine/colour.rs`); plain and text mail are laid out at
`protocol::MEASURE` (612 px) in a body of up to 800 (#173). The window
runs it with the library's `Reader`, taking the crate with
`default-features = false` (no Blitz). `cargo programs` builds it, and its
tests (`owl-reader`'s `reading::`, `colours::`, `network::`, `process::`,
reading the tiles' pixels with `common::Picture`) run it from there. Its
budget (a short mail's first tile under 30 ms, a 300 KB
newsletter's under 100 ms), on purpose, on a release build:

```sh
cargo build --release -p owl-reader
taskset -c 0-3 cargo nextest run --release -p owl-reader process::budget --run-ignored only --no-capture
```

The tray icon (window-reading.md section 11, `src/tray/`) is a
StatusNotifierItem on `DBUS_SESSION_BUS_ADDRESS`, none without it. A click
(`Activate`, after the host's `ProvideXdgActivationToken` when it has one)
tells a connected window (`hello` as `window`) `close` when its last
`window_state` was focused, or unfocused less than `FOCUS_GRACE` (1 s)
before, else `show` with the token; with none connected, it starts
`hocus-owl-window [--account ID]` from beside the daemon, or the program
`OWL_TEST_WINDOW` names, the token in `XDG_ACTIVATION_TOKEN`. The window's
`close` and its frame's close both save the composer's draft before it
ends (`Message::Close`; the window's `composer::closing_the_window…`).
Its tests are the daemon's `tray::`, with a fake
watcher on the bench's bus; the owl's pixmaps as PNG files, to look at:
`OWL_SHOTS=/tmp/shots cargo nextest run -p owl-daemon tray::pixmap
--run-ignored only`.

The dot (daily-use.md section 7) says what is new since he last looked:
conversations with mail that entered the inbox after the look
(`messages.arrived_at`, ms, written by `put_arrived` and Plus tard's
returns; migration 0012) and is still unread there
(`Reader::inbox_new`); red when one is important, amber while an account
section 4.1 would tell needs signing in, blue otherwise. A window's
`window_state {focused: true}` is a look (`Daemon::look`), and so is a
focused window when the tray reads; each writer keeps it in
`meta.looked_at` within a minute and before it stops (`Writer::looked`).
Daemon tests seeding "new" mail set `arrived_at` in SQL; the Gmail-layer
ones (`tray::new_mail…`, `tray::a_plus_tard…`, `tray::an_account_to_sign_in…`)
reuse `notify::world`.

Pruning (daily-use.md section 11, `owl-store`'s `src/prune.rs`, the
daemon's `src/prune.rs`): `Store::prune_step(PruneAt)` does one
transaction of 500 rows at most (records, then the feed, drafts, a live
draft's old versions, old sends' bytes, the fetch log), then removes the
files no row names; `Step::Prune` (with `faults`) kills between the two.
The daemon runs a pass 10 minutes after the start, then daily, one writer
job a step; `OWL_TEST_PRUNE=FIRST[,EVERY]` (ms) for tests. A `changes`
cursor below `meta.feed_floor` is `StoreError::FeedPruned`, the link's
`old_cursor`; `status` carries the last pass (`pruned`). Tests:
owl-store's `prune::`, the daemon's `prune::`; the budget, on purpose:
`taskset -c 0-3 cargo nextest run -p owl-store --features faults
prune::budget --run-ignored only --no-capture`.

Notifications for important mail (daily-use.md section 1, `src/notify/`)
go to `org.freedesktop.Notifications` on the same bus, followed by its
name's owner (none: nothing goes out, nothing is queued). The store says
what to tell (`Store::take_to_tell`: important, unread in the inbox, new
mail stored by keeping up (`put_arrived`) under a day old, or a Plus tard
return; each message's `notified_at` set in the same commit, migration
0010); the notifier, on the event loop at most once a second after the
stores change, holds back an account not "Me prévient" or one a focused
window shows (`window_state`, the window's), groups more than three, and
closes an account's when he looks, a conversation's when it is done, all
at SIGTERM. Its buttons are the user's gestures through `gestures::users`
(the journal, the sender), Annuler `Store::undo_record`; a click shows the
window with the conversation and the compositor's token (`show`, or
`--conversation` and `XDG_ACTIVATION_TOKEN`; the window's `activate.rs`).
Its tests are the daemon's `notify::`, with a fake server on the bench's
bus (`click`, `action`, `dismiss`, `stop`; `tests/notifications.rs`,
shared), on Dovecot through the Gmail layer; the store's `notify::`; the
window's `notify::`.

The same notifier tells an account that needs signing in again
(daily-use.md section 4: once an episode, from its sync's `Run`, woken by
`Daemon::runs`; "Se reconnecter" shows the window with `sheet:
"reconnect"`, or starts it with `--sheet reconnect`) and a send stuck
(section 5: `Store::take_stuck_sends`, `outbox.told_at` of migration 0011
cleared by a trigger when the entry moves; its click shows `place:
"outbox"` and `outbox`, or `--place outbox --outbox ID`). `src/repair.rs`
follows GNOME's accounts while an account waits on them and signs it in
once a change mends it (`GoaSignIn::standing`, `GoaChanges::next_touched`).
`OWL_TEST_CHECK_FOR=SECONDS` shrinks how long a send perhaps sent is looked
for in All Mail. Their tests: the daemon's `signin::` and `outbox::`, the
store's `drafts::a_send_stuck…`, the window's `signin::` and
`writing::show_with_an_entry…`; screenshots `shots::what_a_notification_opens`.

Each open account has a sync in the background process (`src/syncing.rs`,
copy.md section 10): from the user's go (`start_copy`), `Runner::keep_up`
hands the account to owl-sync's `Runner`, on the event loop's own thread
(`LocalSet`), which copies, keeps up and sends the gestures over the
account's writer thread (the writer is owl-sync's `Storage`); pause
stops the copy only (new mail and gestures keep going, on the one
connection a paused account holds). Its `State` becomes the link's and a
nudge is a `Control` to it. `status`
carries each
account's `sync` object, and subscribers get a `sync` event at most once
a second. `hocus-owl status` says it in words (`--json` as objects,
`--wire` with the IMAP verbs sent and refused, and a reader the system
keeps out of its namespaces, as a window told it: `reader_refused`); the
copy panel's Pause and Reprendre are the link's `copy`. Each
account's `daily-budget-mb` (2000) sets its budget; its tests are the
daemon's `sync::`.

The words people read (window-reading.md section 3) are `owl-words`'
catalogue: `words/en.toml` (the reference) and `words/fr.toml`, the same
keys, compiled by its build script (`src/compile.rs`, ported from
Hocuspanda's `hocus-words`) into `owl_words::<section>::<KEY>.get(lang)`
for a text, `owl_words::<section>::<key>(lang, …)` for one with
placeholders (a struct of named fields when several) or a plural (`{ one
= "…", other = "…" }`, both forms in both files), and lists. The build
stops on a key one file lacks, a placeholder the other does not have, a
plural without its forms, or "hocus-owl" in a text but as the command
(the name is Hocus Owl), naming them; French's narrow no-break spaces
are put by the compiler, so the files have plain ones. `Lang` comes from
`LC_ALL`, `LC_MESSAGES`, `LANG` (`Lang::from_lookup` in tests);
`owl_words::when` and `owl_words::number` write dates and numbers as the
mockup does. The background process, the CLI and the MCP server speak
English (`owl_secrets::words`, the daemon's status, `owl_query`'s
`Display`); the window, the session's language.

The window's list (window-reading.md section 5, `owl-window/src/list/`)
reads a list's entries in one store read (`Reader::list`: the inbox's
automated mail folded by source from two conversations on), then its
rows on screen a page of 100 at a time (`Reader::rows`), in the kit's
`VirtualList`. Its tests (`owl-window`'s `list::`) run the window's tasks
with `common::drive`; its budget (a frame and a `j` over 50,000
conversations, under 16 ms), on purpose, on lavapipe, never the GPU:

```sh
OWL_BUDGET_BACKEND=wgpu nogpu cargo nextest run --cargo-profile release -p owl-window budget:: --run-ignored only --no-capture
```

The window (window-reading.md, crate `owl-window`) is
`hocus-owl-window`, which `hocus-owl` runs without argument (or tells the
one open to show itself, through the background process's
`show_window`). It opens the stores read-only, asks the background
process for every change, and starts it from beside itself when none
answers; it runs the reader from beside itself too. Build everything
(`cargo build`) before running it by hand, always on a sandbox of its
own: a short folder (`mktemp -d /tmp/owl-XXXX`: a socket's path stops at
108 bytes, the scratchpad's is too long), and the compositor's socket
named by its absolute path (the sandbox's `XDG_RUNTIME_DIR` is not the
session's). Without a session bus it is dark, has no GNOME accounts and
no screen reader; stop it, and the daemon it started, by their PIDs:

```sh
d=$(mktemp -d /tmp/owl-XXXX); mkdir -m 700 "$d/run"
env -i PATH=/usr/bin:/bin HOME=$d XDG_RUNTIME_DIR=$d/run LANG=fr_FR.UTF-8 \
    WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY target/debug/hocus-owl &
```

Its tests drive it headless (iced's simulator, tiny-skia), on seeded
stores, against a fake or the bench's background process; the look is
judged on screenshots, both themes and languages, on the mockup's world:

```sh
OWL_SHOTS=/tmp/shots cargo nextest run -p owl-window shots:: --run-ignored only
```

Screen readers (section 13, `src/a11y/`) get our own AccessKit tree,
built from the model by each part (`Window::accessible`), handed to
AT-SPI by `accesskit_unix` while an assistive technology listens; the
reader's subtrees are grafted under their messages. AT-SPI's adapter
drops a heading's level and a table's counts (AccessKit's issues 843,
854, 871): the names say them meanwhile. The tree's tests are
`accessible::`; through AT-SPI itself, on a bench bus with its own
accessibility bus and registry (python3-gi and gir1.2-atspi-2.0
needed), on purpose:

```sh
cargo nextest run -p owl-window atspi:: --run-ignored only --no-capture
```

The composer (writing.md section 2, `owl-window/src/composer/`, the
kit's `ui::composer`, `ui::recipient_field`, `ui::history`) is opened
with `Message::Composer(composer::Msg::Open(Open::…))`: drafts through
the link, saves paced to one a second, files through the FileChooser
portal (`Desktop::chosen` stands for it in tests), Envoyer only on the
user's press or Ctrl+Enter. Its tests are `composer::` (a fake
background process that keeps each draft request with when it came,
`FakeDaemon::open_as` and `drafts`); its screenshots `shots::the_composer`.

Writing's places (writing.md sections 6 and 8, `owl-window/src/sending/`,
`src/app/writing.rs`, the kit's `ui::outbox_bar` and `ui::reply`):
Nouveau message and `c`, the reader's Répondre `r`, À tous `a` (`* a`
still checks all), Transférer `f`, Brouillons and a row's "brouillon en
cours", the outbox's bars at the window's foot (fed by the link's `outbox`
events, their buttons its `outbox` requests; `z` in a hold is `outbox`
`cancel`), Boîte d'envoi, "Ta réponse · <état>". Its tests are
`writing::` (the fake answers `outbox`; a test moves an entry with an
`Event::Outbox` and the countdown with `sending::Msg::Tick`); its
screenshots `shots::the_places_of_writing`.

`mailto:` links (daily-use.md section 6) are read by `owl_compose::mailto`
alone (to, cc, subject, body; what else a link asked comes back by kind,
`owl_types::LeftOut`); `draft_open {mailto}` fills a new message from it.
The reader's `mailto:` links write from the mail's account ("Écrire à …"
on the status line; a deceptive one, its text another domain's address,
asks first). `hocus-owl mailto:…` (the desktop file's `Exec=hocus-owl %u`)
is `show_window {mailto}`, then `show {mailto}` or the window started with
`--mailto`; its De is a choice until a key is typed. Tests: owl-compose's
`mailto::`, the daemon's `mailto::` and `drafts::a_mailto…`, the window's
`mailto::` (fixtures `mailto/`), `shots::the_mailto_links`.

Every control that shows no words says them on hover, with its key
(section 9): the kit's icon-only controls take a `ui::Hint`; a control
whose words show but not its key takes `.tip_key`; the keys live in
`src/shortcut.rs`, and screen readers get them as `Node::shortcut`
("raccourci : f"). Tab in the composer (section 10) goes through
`composer::Spot`s: the window asks iced which field has the focus
(`Message::ComposerKey`), a button reached is the composer's own focus
(`ui::ringed`). Tests: `accessible::every_control…`,
`composer::tab_goes…`, `shots::tips`.

`read_only::` runs every flow of the window over the bench's Dovecot and
ends with each HIGHESTMODSEQ and flag unchanged and the journals empty.
The reader process runs under the window; one that cannot enter its
namespaces is said by `hocus-owl status` once a window told the
background process (`reader_refused`).

Paths: configuration `$XDG_CONFIG_HOME/hocus-owl/config.toml`; an
account's store `$XDG_DATA_HOME/hocus-owl/<account id>/`; the socket
`$XDG_RUNTIME_DIR/hocus-owl/daemon.sock` (docs/spec/foundations.md).
Update this file as commands land.
