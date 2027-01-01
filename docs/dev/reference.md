# How each part works and is tested

Moved out of CLAUDE.md (2026-11-27) so that agents load it on demand, not at
every start. One `##` section per part: list them with
`grep -n '^## ' docs/dev/reference.md` and read only the one you need
(`sed -n A,Bp`). Update the section of what you change as commands land.

## The crates

One line a crate of `crates/`: what it is, and what it must not know. A
new crate gets its line here.

- `owl-apart`: the set-apart check, rules as data; no I/O, no store (the
  senders and conversations the user names are the store's).
- `owl-bench` (tests only): the test bench, a sandbox per test with its
  helpers (Dovecot, the fault proxy, SMTP, D-Bus, keyring, FakeGoa); knows
  none of our crates but `owl-confine`.
- `owl-cli`: the `hocus-owl` command (the window, `mailto:`, `status`,
  `check`, `mcp`); opens no store, asks the background process over the
  link.
- `owl-compose`: a draft to the exact bytes sent; no store, no socket, no
  IMAP, no network.
- `owl-config`: the folders hocus-owl uses and its configuration file;
  only the background process writes the file; no socket, no store.
- `owl-confine`: a worker's confinement (an empty root, else Landlock; no
  socket); depends on nothing of ours, knows nothing of mail.
- `owl-daemon`: `hocus-owl-daemon`, the background process, the one writer
  of the stores, the configuration and the keyring; the only crate that
  writes.
- `owl-extract`: an attachment's text, in the confined worker
  `hocus-owl-extract`; no store, no network.
- `owl-facts`: what a row says of a message (automated, direct, fold,
  authentication, deceptive links); rules as data, no I/O, no list of
  known senders.
- `owl-harness` (tests only): the background process's and the MCP
  server's sandbox, stores of invented mail, the daemon by PID.
- `owl-imap`: the IMAP client, its wire guard and the gesture session; no
  store, and nothing bridges its library's `log` to our logs.
- `owl-link`: the local socket's protocol (requests by domain in
  `src/request/`), client and server halves; no business logic, no
  SQLite.
- `owl-mcp`: the MCP server on stdio; opens no store, every tool a request
  on the link; no tool sends, deletes or trashes.
- `owl-mime`: a raw message to what the store keeps (headers, ids, the
  text a reader sees); no I/O.
- `owl-net`: what IMAP and SMTP share below their protocols (TLS, the
  failed handshake, XOAUTH2), and a small HTTP client (the window's
  remote images, the one-click unsubscribe); knows neither mail protocol.
- `owl-query`: the search's query language, parsed with spans; no store
  (folding and SQL are `owl-store`'s).
- `owl-reader`: `hocus-owl-reader`, Blitz in a confined process, and the
  client the window runs it with; no network code.
- `owl-sanitize`: the sanitizer of every mail's HTML (ammonia and the CSS
  step), the shared CSS colour parser and HTML escape; no Blitz, no
  reader client, so the composer can take it.
- `owl-secrets`: app passwords in the Secret Service and GNOME's accounts'
  tokens; no plain-file fallback, no store, no socket.
- `owl-spell`: the composer's spell-check on the system's hunspell
  dictionaries (fr and en, spellbook); no I/O but reading them, no
  store.
- `owl-smtp`: the SMTP connection, step by step, under its guard; no
  store, no message building.
- `owl-store`: one account's store (raw files, SQLite, the journal); no
  socket, no IMAP; only the background process writes it.
- `owl-sync`: one account's sync (survey, first copy, keeping up,
  threads, the senders); no socket, no window.
- `owl-types`: the shared vocabulary (accounts, identities, gestures,
  rights); no I/O, no other crate of ours.
- `owl-window`: the iced window; reads the stores read-only, every change
  asked over the link; its loop never blocks.
- `owl-words`: the words people read, French and English, and `Lang`; no
  I/O, no other crate of ours.

## Test-only features (faults, test-clock, raw)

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

The tests' switches, the `OWL_TEST_*` variables, are read in debug
builds only (`cfg(debug_assertions)`, through `owl_link::test_switch`, or
a `#[cfg(debug_assertions)]` module): the tests, `cargo programs` and the
full suite build debug programs, and the package is the release build
(`packaging/deb/build.sh`), which reads none of them whatever its
environment says. A feature would have to be named in `cargo programs`,
CI and every hand build; `debug_assertions` follows the profile alone.
`packaging/deb/check.sh` fails when a packaged program still holds an
`OWL_TEST_` name, so a switch read without the guard cannot slip in.

- Where it connects and what it trusts: `OWL_TEST_IMAP` (every account's
  IMAP server, plaintext, on this machine), `OWL_TEST_SMTP` and
  `OWL_TEST_SMTP_CERT` (every submission server, trusted by that
  certificate), `OWL_TEST_DNS` (the DNS answers, a file), `OWL_TEST_WEB`
  and `OWL_TEST_WEB_CERT` (the one-click unsubscribe's POST, whatever its
  host, to that address on this machine, trusted by that DER
  certificate), `OWL_TEST_WINDOW` (the window's program the background
  process starts).
- Time, in milliseconds unless said, unset in use
  (`crates/owl-daemon/src/test_timers.rs` for the first five):
  `OWL_TEST_HOLD_MS` (Envoyer's 10 s hold), `OWL_TEST_GATHER_MS` (IDLE's
  2 s gathering), `OWL_TEST_LOOK_MS` (the notifier's and the tray's 1 s
  looks), `OWL_TEST_UNDO_MS` (Annuler's 10 s toast), `OWL_TEST_UPLOADS_MS`
  (the drafts' 5 s upload pass), `OWL_TEST_CHECK_FOR` (seconds: a send
  perhaps sent is looked for in All Mail), `OWL_TEST_PRUNE` (`FIRST` or
  `FIRST,EVERY`: the pruning passes), `OWL_TEST_UPGRADE_FAST` (an
  upgrade's minutes made seconds), and `hocus-owl mcp`'s
  `OWL_TEST_WAIT_FOR_SERVER_MS` (a gesture's 5 s wait).
- `OWL_TEST_VERSION`: a program says that version (an old one, daily-use.md
  section 3.11); `OWL_TEST_TASK_PANICS` and `OWL_TEST_TASK_ENDS` name a
  long task (`serving`, `rescanning`, `pruning`… in `main.rs`) that
  panics, or returns, as it starts (`tasks::`); `OWL_TEST_ACCOUNT_PANICS`
  names an account (its id) whose sync panics in its first two turns.
- `OWL_TEST_PASSES` (`test_timers.rs`; the bench sets it): each pass of
  the notifier and of the drafts' uploads is logged with the store's
  `seq` it read (and the notifier's, each account's sign-in), which
  `Daemon::passed` waits for (section "Waits in the tests").
- Kept, not a program's: `OWL_TEST_GMAIL` names the Gmail test account
  for the tests run on purpose (section "Tests on the Gmail test
  account"); only `owl-bench` reads it, which no program links.

owl-harness sets the daemon's timers for every daemon it starts
(`owl_harness::TIMERS`: hold 2 s, gather 300 ms, looks 200 ms, toast 2 s,
uploads 500 ms), a test passing its own where it needs more (upgrade's
held send, 4 s); a test's "nothing more comes" waits a few looks. The
bench's Dovecot answers a refused login at once (`auth_failure_delay =
0`).

The kill loops (`copy_kills::killed_twenty_times_*`,
`sending::sync_06_*`, `apart::a_kill_mid_rescan…`,
`crash::kill_at_random_moments`) and
`runner::new_mail_is_stored_within_five_seconds` (the plain twin of
`…_on_gmail`) are left out of CI's
profile and run weekly: `cargo nextest run --workspace --profile weekly`
(`.config/nextest.toml`, one list in both profiles).

## Waits in the tests (#260)

A test waits for an event (a proxy's command, a log line, a state on the
link) or polls with a deadline (`WAIT`, `PATIENCE`); a delay it measures
is printed, not asserted (`link::a_subscriber_is_woken_by_each_commit`,
`tray::an_agent_s_mark_turns_it_red`,
`sync::a_gesture_reaches_the_server_while_the_copy_runs`). Proofs that
nothing happens end on the event that would follow it: a paused account's
IDLE after its last fetch (`sync::idle_after_fetch`), a keeping-up turn's
IDLE, a reload's "configuration read again", the drain's log line before
an upgrade. The notifier's and the uploads' passes are logged with the
store's `seq` they read (`OWL_TEST_PASSES`): `Daemon::passed` waits for a
pass past the test's own change (`Bench::seq`), and `passed_with` for
the notifier's last pass reading an account's sign-in as said
(`notify::looked`, `signin::no_more`, `outbox::no_more`, `cut_off::`).
A pass already logged answers when it read the change, the store being
what it decides on; a change outside the stores (a window's state, a
look) is followed by a harmless store change (a list's mail, a gesture
that must not be told), so that the pass waited for began after it. The
server changing hands, for the notifier's line saying so
(`notify::heard`). The window's tests wait for its tasks to end
(`Driven::settled`: what the daemon was asked, it answered;
`mailto::`). Fixed waits left, and why:

- Nothing marks "no more will come" (proofs of silence, which can miss a
  bug under load but never fail by chance):
  `sync::needs_sign_in_then_limited_by_the_budget` (3 s) and
  `runner::` "no login after" (2 s): needing the user, the account waits
  on no timer, only a control; the wait guards an immediate retry.
  `prune.rs` (`WAIT / 10`): a daily pass not run again within its period,
  which only time shows. `tray.rs` (1.5 s, the window closed: nothing
  changes), `owl-sync` `later.rs` (1.5 s of the clock's looks),
  `outbox.rs` (`check_for`: never sent again by itself).
- Past a spec's span, counted from the daemon's own instant before its
  answer, so never short: `tray.rs`'s three 1.1 s (the click's 1 s grace).
- No event before a release: `runner.rs` (1 s, a second suspend heard
  while a LOGIN is held); `owl-sync` `outbox.rs` (300 ms before a stop).
- Not CI's: the Gmail test account's tests (`owl-sync/tests/gmail/`,
  Gmail's own pace), `owl-window` `copy.rs` (a measure of the window's
  CPU while a copy runs: Xvfb started, the window at rest).
- Sleeps that only pace a poll with a deadline (20 to 200 ms) stay.

## The gesture path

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

## The gesture session and its guard

Gestures reach a server only through `owl-imap`'s `GestureSession`
(`connect_gestures`), used by the sender alone: its connection's guard
reads each changing command's arguments, in every build, and refuses
any form section 12 of docs/spec/triage.md does not name (a refusal is a
bug: the account in `error`). The copy's connection keeps the read-only
guard. `hocus-owl status --wire` counts the verbs each sent and refused.

## The sender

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

## The test bench (owl-bench)

The test bench (`crates/owl-bench`) starts, per test, a private Dovecot,
a fault-injecting proxy and a private keyring. A test's own process runs
in the developer's environment: code under test reads the sandbox's
variables (`Sandbox::var`, `Paths::from_lookup`), never the process's,
and reaches D-Bus only through `owl_bench::connect`, which refuses any
bus the bench did not start. Start helpers from the test's own thread
(their parent-death signal follows it).

## The bench's Dovecot and fault proxy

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

## Gmail without a Gmail server (the Gmail layer, FakeGoa)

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
message's place in INBOX (removed: moved to Archive); `[MODIFIED]` names
sequence numbers, each told with its UID in a `FETCH`, as Gmail does even
for a `UID STORE` (Dovecot's own, for flags, rewritten so); `UID MOVE` to
Trash takes `\Inbox` away and keeps the other labels, as Gmail does,
`COPYUID` naming All Mail's UIDs; from Trash to All Mail it archives, the
labels with it. Not Gmail's: a message entering or leaving INBOX gets a
new All Mail UID (the client hears `EXPUNGE`, `EXISTS`); the layer still
takes the former UID in `UID FETCH`, `STORE` and `MOVE`, and other
sessions read such a move whole (their commands wait while it runs, then
a `NOOP` of the layer's syncs them first). Find messages by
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

## The bench's SMTP responder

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
`Act::Hold` (until `smtp.release()`: a step kept in flight until the
test saw what it waits for), `Act::Cut`, and at the final dot `Act::CutKept` (kept, unanswered:
SYNC-20); `script_where(step, "bob@example.org", act)` for the session
whose lines hold those words; and reads `lines()` (each with its answer,
an `AUTH`'s secret never), `messages()` (envelope, bytes, `Fate`, the
UID `filed` in Sent), `wait_for`. `Proxy::smtp(smtp.addr())` puts the
fault proxy in front, reading nothing of SMTP: its byte and connection
faults only. `dovecot.header(mailbox, uid, "Bcc")` reads what a copy in
Sent kept; `proxy.answer_no("APPEND", …)` answers before the literal,
which then never comes.

## Sending: owl-smtp and owl-net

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

## The outbox's sender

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

## The link's drafts and outbox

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
changed; an `outbox` event carries its `sent_copy` (a plain server's copy
still owed, `pending` or `appending`: an uncertain send asks at once, and
"Envoyé ; copie dans Envoyés pas encore faite"). Its tests: the daemon's `drafts::` (on the Gmail bench with the
responder, and a plain account on Dovecot with the responder on 587).
Which connection's composer is on which draft is the daemon's
(`src/drafts/held.rs`, in memory): a connection that ends closes the
drafts it held, and a store that opens closes those a run before left
open (`Store::close_open_drafts`, in the writer). A window that outlived
that closing takes its draft back when its link is back
(`composer::Msg::Relinked`: `draft_open` named, then a save), and the
store brings back a draft that ended empty, opened again or saved. Its
tests: the daemon's `left_open::`, on a seeded store without a server (the
window killed there is a process the test starts, which says hello as the
window does: the real one needs a display), and the window's
`composer::the_link_back_…`.

## The copy's tests and its rate

For the copy's tests: `dovecot.append(mailbox, &[(bytes, date)])` seeds
thousands of messages with their INTERNALDATE in one connection,
`dovecot.snapshot()` reads every HIGHESTMODSEQ and flag (both must be
unchanged after a copy), and `proxy.commands()` lists the commands
clients wrote with the bytes each was answered with. The copy's rate on
the bench, on purpose:

```sh
cargo nextest run -p owl-sync copy_speed --run-ignored only --no-capture
```

## The search and its budget

The search (`Store::query`/`Reader::query`, search-mcp.md sections 2–3)
runs an `owl-query` query for an `Audience`; its budget on spike 9's
corpus (`OWL_BUDGET_MESSAGES`, 150,000 by default), on purpose:

```sh
taskset -c 0-3 cargo nextest run -p owl-store search::budget --run-ignored only --no-capture
```

## Reading through the link

Reading goes through the link (search-mcp.md sections 3, 5, 6):
`accounts`, `search`, `conversation`, `attachments`, `attachment_text`,
`changes`, and `set_agents_rights` (the read right, written by the
background process). The audience is the hello's: an `mcp` hello's agent
sees what the account's `agents-read` lets it, under `[agents] on` and 300
reading calls a minute per agent name; `window` and `cli` see everything.
The answers are the MCP tools' JSON (`owl_link::reading`); their tests,
the daemon's `reading::`, seed stores with `owl_sync::whole` and set the
set-apart verdicts in SQL.

## Set apart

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

## The MCP server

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

## Keeping up (Runner)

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

## owl-harness

The tests of the background process and of the MCP server share
`crates/owl-harness`: the bench's sandbox with a configuration, stores
seeded before the daemon runs, the daemon started and stopped by its PID,
clients on its socket.

## Tests on the Gmail test account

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
once after `Control::SignedInAgain`. `owl-sync`'s `gmail::drafts::`
(writing.md sections 4 and 14, Sprint 10) upload drafts addressed to the
test account, never sent: a formatted version read back, a version
replaced with the test label the phone gave carried to the new one,
Supprimer, the phone's own version raising the conflict.
`gmail::sending::a_signature_taken_from_gmail_s_sent_mail…` finds the
logo signature the maintainer sent once from Gmail's page (its logo is an
`https` image: the window fetches it at "La garder", so the test sends its
own PNG in its place) and sends it to the test account. No alias is tried
there (the maintainer's choice: the bench only). Their "phone"
(`owl_bench::GmailPhone`, a raw IMAP client) appends a small mail, sets
the test label on it, archives it, or replaces a draft (`append_to`
Drafts, `move_to` the Trash), as copy.md section 13 and triage.md
section 14 allow. Run them on purpose
only (about an hour; the gestures alone, `gmail::gestures::`, about ten
minutes):

```sh
OWL_TEST_GMAIL=<the test account's address> cargo nextest run --run-ignored only gmail::
```

## Attachments' text (owl-extract)

The background process reads attachments' text with `hocus-owl-extract`
(crate `owl-extract`, copy.md section 8), started from beside its own
program, one at a time, under spike 10's limits; `cargo programs` builds
it, and its tests run it from there (`owl-extract`'s `worker::`, the
daemon's `extract::`). It confines itself as the reader does, with an
empty root, and says how on its first line. Both workers'
`confinement::` tests run their probe (`--confinement-probe`,
`owl_bench::probe_confinement`): a file in the test's home folder and the
test's sockets out of reach. Spike 10's files are made by
`owl_bench::attachments`.

## The background process by hand, signals, check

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

## The package (.deb)

The package (daily-use.md, section 2) is a `.deb` built by our script
with `dpkg-deb` and `dpkg-shlibdeps`: the release build of the five
programs alone (no test feature), `OWL_VERSION` set to
`<Cargo's>+<UTC time>.g<commit>`, laid out by `packaging/install.sh`
(the five in `/usr/libexec/hocus-owl/`, `/usr/bin/hocus-owl` a link, the
desktop file, the icons, the user unit, the one autostart entry, the
workers' AppArmor profiles), then checked by `packaging/deb/check.sh`
(files and modes, both desktop entries' `Name=Hocus Owl`, each program's
`--version`, the profiles parsed by `apparmor_parser -Q`, lintian when
installed). The profiles (`packaging/apparmor/hocus-owl`) give the
reader and the extractor their user namespaces where Ubuntu restricts
them (daily-use.md section 2.8); never load them into the developer's
kernel: `apparmor_parser -Q` parses without loading. `packaging/deb/third-party.py` (cargo-about, `cargo install
--locked cargo-about --features cli`) writes every crate's licence into
`/usr/share/doc/hocus-owl/THIRD-PARTY.md.gz`, from `deny.toml`'s accepted
list (opening.md section 5.5); never committed. Never `dpkg -i` it on the
developer's session: installing is the maintainer's.

```sh
set -o pipefail
CARGO_TARGET_DIR=… ~/github/hocus-panda-tools/capped packaging/deb/build.sh   # prints the .deb
```

## Programs finding each other, launcher icons, the user unit

Each program finds the others beside the path it read at its start
(`owl_config::program`), never `current_exe()` later. The owl's images
(the launcher's in `packaging/icons/`, the tray's and the notification's
in `crates/owl-daemon/src/tray/owl/`) are rendered from
`mockups/icons/*.svg` by the daemon's ignored test
`tray::pixmap::tests::owl_icons` (run it on purpose after changing a
drawing; `the_committed_images_are_the_svgs_drawn` fails until then); the
window draws the SVGs themselves (`ui::owl`). `hocus-owl-daemon
--session` asks the user's service manager for `hocus-owl.service` (`StartUnit`) and is the background
process only without one; a second one finding the lock taken ends with
status 3. Run as the unit (`INVOCATION_ID`), the windows it starts are
moved into a scope of their own first. The session's bus closing stops it
as SIGTERM does; a stop drains first (30 s): a record being sent and a
submission signed in finish, nothing new starts (owl-sync's
`Runner::draining`).

## Upgrades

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

## Adding an account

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

## The window's requests and test DNS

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

## The user's own requests

The user's own requests the window sends (search-mcp.md section 9):
`set_agents_rights` (which alone writes `config.toml`), `search` under a
`window` or `cli` hello, `set_apart` and `set_apart_list` (the user's
alone); their tests are the daemon's `user_requests::`. hocus-owl never
runs `claude mcp add` (README.md has the line for the user).

## The reader (owl-reader) and its speed

The reader (window-reading.md section 6, crate `owl-reader`) is
`hocus-owl-reader`: Blitz in a process of its own, which first confines
itself (`owl-confine`, decision 0003: an empty root holding its fonts
only, else Landlock; no socket; it says which in its `ready`, and runs
without where both are refused), cleans every body (ammonia and the CSS step),
draws it in 512 px tiles, and reports the links it shows (deceptive ones by
`owl-facts`), the characters it hides (counted for display only) and the
body's AccessKit subtree, on its standard input and output. After
cleaning it sorts each HTML mail by what it declares (`engine/sort.rs`,
#174: dark styles, designed on its paper card, else text mail on the pane,
its colours kept at their contrast on white in the dark theme by
`engine/colour.rs`); plain and text mail are laid out at
`protocol::MEASURE` (840 px) in a body of up to 840, an HTML mail's page
at `protocol::DESIGN` (800) at most (#173, #181). The window
runs it with the library's `Reader`, taking the crate with
`default-features = false` (no Blitz). `cargo programs` builds it, and its
tests (`owl-reader`'s `reading::`, `colours::`, `network::`, `process::`,
reading the tiles' pixels with `common::Picture`) run it from there. Its
speed (spike 5's goal: a short mail's first tile under 30 ms, a 300 KB
newsletter's under 100 ms) is followed by hand when the reader changes,
on a release build: no test times it (#229). What a test guards is
counted: `engine::tests` checks that the passes after Blitz's layout
(tables, breaks, quirks, `normal` line heights) lay a page out again
only for what is measured on it.

## The reader's reference mails

Blitz is a pinned beta, and five passes after its layout (tables and
their widths, breaks, quirks, `normal` line heights) put back what a
browser does there. An upgrade can break a pass or make it a double fix.
`owl-reader`'s `reference::` tests guard that (#253): invented mails of
the shapes met (`crates/owl-reader/tests/reference/`, its `SOURCE`),
each with Firefox's boxes for a few of its elements kept beside it
(`NAME.boxes.json`); one test a mail. An element is the one holding the
first text that starts with the words its mail's `Measured:` comment
names, as the reader's text runs give it; its box is compared within
half a pixel (`TOLERANCE`, its reason beside it).

Firefox lays out the page Blitz is given, from the reader's own cleaning
(the example `reference-page`, `engine::reference_page`: the light
theme, a 656 px body as the tests', the doctype of the mail's mode), not
the raw mail: the test compares Blitz and the passes, not the cleaning.
One declaration differs there, said in `reference_page`.

Where the reader differs today beyond the tolerance, the test holds a
known difference: the reader's box and why (a pass or a Blitz gap). It
fails when that box changes, and when it comes to match Firefox's: look,
then remove the entry or update it.

**When**: at each Blitz upgrade (and Firefox's numbers again when a
mail is added or changed). **How**, from the repository's root, Firefox
installed (`FIREFOX=` names another one):

```sh
CARGO_TARGET_DIR=... python3 crates/owl-reader/tests/reference/measure.py [NAME...]
cargo programs && cargo nextest run -p owl-reader reference::
```

The script builds the example, serves the pages on `127.0.0.1`, runs
Firefox headless on a profile it makes in a temporary folder (its HOME
and XDG folders there too, no display, no session bus), measures in a
frame 656 px wide at a scale of 1, stops that Firefox by its PID and
deletes the folder. The fonts are the system's: the mails name Arial
(Liberation Sans in both) and Liberation Mono, or none (the page's
`sans-serif`, fontconfig's in both).

**A failure** names the mail and the element, the reader's box and
Firefox's. After a Blitz upgrade: a box that moved past the tolerance is
a pass that no longer fits (look at the pass the mail's comment names),
or Blitz now doing what the pass did (the pass may go); a known
difference that changed or vanished is to be looked at, then its entry
updated or removed. Never widen the tolerance to pass. After a change of
a mail or of the cleaning: measure again.

## The tray icon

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
`OWL_SHOTS=/tmp/shots cargo nextest run -p owl-daemon
tray::pixmap::tests::shots --run-ignored only`; the window's head strip:
`owl-window shots::the_head_strip`.

## The dot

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

## Pruning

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

## Notifications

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

## Sign-in and stuck-send notifications, repair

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

## The sync in the background process, status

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

## The words (owl-words)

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

## The window's list and its budget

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

## The window: by hand, headless tests, screenshots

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

A test presses a key through `tests/keyboard.rs` (`Layout::French.typing("#")`,
`holding`, `at`, `locked`, `keypad`, `named`), never with an event written
by hand: a press names two keys, the one its place types alone (`key`)
and the one typed (`modified_key`), and they differ for every key behind
Shift, AltGr or Num Lock. With Ctrl held, the press carries the text xkb
gives: a control character for a letter, the comma itself for `,`, which
a focused field types. The window reads every key in one place,
`Stroke::of` (`app/keys.rs`).

Printing (gmail-misses.md section 4) goes through the desktop's Print
portal only. Tests never reach the session's: `owl_bench::FakePrint`
owns the portal's name on the bench's private bus (so not beside
`FakePortal`), answers `PreparePrint` at once (`Dialog::Print`: A4 and
`PRINT_TOKEN`; `Dialog::Cancel`), and keeps what `Print` is handed
(`printed()`); the window reaches it with `Desktop.portal` set to that
bus (`reader::scene_printing`). The window's `printing::`; the reader's
`printing::` makes the PDF itself. The S59 shots write the PDF handed
over as `s59-printed.pdf`. Printing for real on GNOME is done by hand.

## Motion

What moves (opening.md section 6) is timed in the kit's `ui::motion`
(times, curves, `Pace`: the monotonic clock, or `Pace::manual()` in
tests); the list's rows (`list/moves.rs`), the sheets, the toasts and the
outbox's bars take their pose from it, and the window asks
`window::frames()` only while `Window::moving()`. The desktop's reduced
motion comes from the Settings portal (`reduced-motion`, else GNOME's
`enable-animations`; `FakePortal::set_reduced_motion`,
`set_animations`) as `Message::Motion`: everything shows its end at once.
Tests: the window's `motion::` (frames by hand, `Screen::frame`); the
rest is judged by hand, in the window.

## Screen readers (AccessKit, AT-SPI)

Screen readers (section 13, `src/a11y/`) get our own AccessKit tree,
built from the model by each part (`Window::accessible`), handed to
AT-SPI by `accesskit_unix` while an assistive technology listens; the
reader's subtrees are grafted under their messages. AT-SPI's adapter
drops a heading's level and a table's counts (AccessKit's issues 843,
854, 871): the names say them meanwhile. The tree's tests are
`accessible::`; at each view they reach, `described::same_controls`
clicks the view headless at every widget (under the pointer, each
scrollable paged) and fails when a click gives what no node's click
gives, or the reverse, or the fields differ in number: a control added
to a view needs its node. Through AT-SPI itself, on a bench bus with its own
accessibility bus and registry (python3-gi and gir1.2-atspi-2.0
needed), on purpose:

```sh
cargo nextest run -p owl-window atspi:: --run-ignored only --no-capture
```

## The composer

The composer (writing.md section 2, `owl-window/src/composer/`, the
kit's `ui::composer`, `ui::recipient_field`, `ui::history`) is opened
with `Message::Composer(composer::Msg::Open(Open::…))`: drafts through
the link, saves paced to one a second, files through the FileChooser
portal (`Desktop::chosen` stands for it in tests), Envoyer only on the
user's press or Ctrl+Enter. Its tests are `composer::` (a fake
background process that keeps each draft request with when it came,
`FakeDaemon::open_as` and `drafts`); its screenshots `shots::the_composer`.

## Writing's places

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

## mailto: links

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

## Hints, keys and Tab

Every control that shows no words says them on hover, with its key
(section 9): the kit's icon-only controls take a `ui::Hint`; a control
whose words show but not its key takes `.tip_key`; the keys live in
`src/shortcut.rs`, and screen readers get them as `Node::shortcut`
("raccourci : f"). Tab in the composer (section 10) goes through
`composer::Spot`s: the window asks iced which field has the focus
(`Message::ComposerKey`), a button reached is the composer's own focus
(`ui::ringed`). Tests: `accessible::every_control…`,
`composer::tab_goes…`, `shots::tips`.

A room's gear (window-reading.md, section 4) shows on the account shown
and under the pointer. The room's layout follows the pointer (its marks
make room for the gear), which iced's `hover` cannot do: the sidebar
keeps which room the pointer is on (`sidebar::Message::Over`, `Left`,
from the room's `mouse_area`). Outside the composer, Tab walks the
reader's links only and no room takes the keyboard's focus: screen
readers reach every gear, after its room, and the keyboard opens the
open account's settings with Ctrl+`,` (`Message::SettingsKey`, read with
the other keys in `app/keys.rs`). Tests: `sidebar::a_room_s_gear…`,
`accessible::each_room…`, `keys::ctrl_and_a_comma…`; screenshots
`shots::the_room_s_gear`.

## read_only::

`read_only::` runs every flow of the window over the bench's Dovecot and
ends with each HIGHESTMODSEQ and flag unchanged and the journals empty.
The reader process runs under the window; one that cannot enter its
namespaces is said by `hocus-owl status` once a window told the
background process (`reader_refused`).
