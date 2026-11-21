# Sprint 2: the proposed tickets

From [foundations.md](foundations.md), in the order to build them. Each
is one agent's lot on a branch `<type>/<name>` from `sprint/2`, merged
into it once its tests pass. Sizes: S (an hour or two), M (half a day),
L (a day). Written as issues once the spec is approved.

## 1. Workspace and CI

**What**: the cargo workspace with the eight crates of the spec, empty
but for their boundaries; `rust-toolchain.toml` (1.99.1), edition 2024,
`[workspace.dependencies]`; `deny.toml` (permissive licences, no
exceptions yet); `.config/nextest.toml` (`[profile.ci]`, `fail-fast =
false`, `retries = 0`); `.cargo/config.toml` (`TZ`, `LANG`, the
`programs` alias); `spikes/` excluded; `.github/workflows/ci.yml`, one
job as the spec's section 9 says.
**Done when**: CI is green on `sprint/2`; a change under `docs/` alone
starts no run; `cargo deny check` and `cargo machete` pass; each crate has
a `tests/main.rs` with one trivial test.
**Size**: M

## 2. Shared types and the configuration file

**What**: `owl-types` (account ids and their slugging, message
identities, a UID type that carries its mailbox and UIDVALIDITY, the
gesture kinds, rights, who acts, Gmail identity comparison without dots);
`owl-config` (XDG paths, refusing without `XDG_RUNTIME_DIR`;
`config.toml` version 1 read, validated and written atomically;
`defaults.toml`; the last good configuration kept when a file is
invalid).
**Done when**: tests cover slugging and its `-2`, the dots rule, a round
trip of the example in the spec, an invalid file reported by line and not
overwritten, the code's defaults equal `defaults.toml`.
**Size**: M

## 3. Test bench: sandbox and private keyring

**What**: `owl-bench`'s sandbox (fresh `HOME`, `XDG_*`, short runtime
folder, no session bus); starting and stopping helper processes by PID
with a parent-death signal; a private `dbus-daemon` with an unlocked
`gnome-keyring-daemon`, refusing any other bus; "missing program" failures
that name the program.
**Done when**: a test sees only its sandbox's paths; killing a test
leaves no helper running; the keyring guard refuses a foreign bus; CI
installs D-Bus and gnome-keyring and the tests pass there.
**Size**: S

## 4. Secrets and the sign-in interface

**What**: `owl-secrets`: app passwords in the Secret Service through oo7
(one item per account, the spec's attributes); the sign-in interface and
its outcomes (credentials, *needs sign-in*, *unavailable*, *try later*);
a test double; the GOA implementation left as a stub that says
"Sprint 3".
**Done when**: on the bench's private keyring, an app password is
stored, read, replaced (one item left) and removed; a missing Secret
Service gives *unavailable* in plain words; a removed secret gives
*needs sign-in*; no secret appears in logs.
**Size**: S

## 5. Store: schema v1 and migrations

**What**: `owl-store` opening an account's store: folders and
permissions, WAL and `synchronous=FULL`, the account id check, schema v1
(the spec's tables), the migration runner, refusal of a newer store, a
read-only opening for readers.
**Done when**: a fresh store has every table; a store under the wrong
folder and a newer store are refused in plain words; a store built at
"version 0" with rows migrates and keeps them (the pattern each later
migration copies); a reader opens it while the writer writes.
**Size**: M

## 6. Store: blobs, crash safety and recovery

**What**: writing a message (blob in the spec's order, then its rows, a
fetch-log row before them when asked); reading a blob with its hash
check; recovery at start (`tmp/` emptied, orphans swept, fetch-logged
blobs kept); the pause at the first `SQLITE_FULL` or I/O error, and the
free-space reserve; `check` (every blob hashed); the `faults` feature
with its step hooks. Reread `spikes/store/src/store.rs` and port what
holds.
**Done when**: the spike-10 tests pass on the product's code: kill -9 at
each step and 40 times at random, "no space left" at each step,
`RLIMIT_FSIZE` on the writer; a corrupted blob is reported damaged, never
returned.
**Size**: L

## 7. Store: the search index

**What**: the folding (ported from `spikes/store/src/text.rs` after a
reread), `fts_messages` and `fts_attachments` (contentless, `unicode61
remove_diacritics 2`), written in the message's transaction; a search of
words, prefixes and phrases, newest first, with the hit count;
`fold_version` recorded.
**Done when**: CONT-52's NFD sentence is found by the eight queries of
the spec; a hidden word that was not given as visible text finds nothing;
a message killed before commit is neither stored nor indexed;
attachment text added later finds its message.
**Size**: M

## 8. The journal of gestures

**What**: the `journal` table's records and their states (an enum); the
undo data; the view readers show (server state with waiting records
applied); undo (cancel a waiting record; a new record of deltas for a
done one); resume after a crash; the rights and limits check for agents
(the account's "do" right, 200 conversations a call, 600 gestures a
minute); the `changes` feed. Two kinds: read/unread, archive/back to the
inbox. Reread `spikes/mcp/src/store.rs`'s journal first.
**Done when**: the spec's section 6 tests pass: undo exact, a change in
between kept, a waiting record cancelled without trace, a kill between
record and apply resumes once, refusals in plain words naming the
setting.
**Size**: L

## 9. The local link

**What**: `owl-link`: the protocol's messages (hello, welcome, refusals,
requests, answers, errors with `code` and `words`, events), JSON lines
with the 1 MiB cap, the protocol number and its rule, a client and a
server half on tokio, the peer's user id check. No business logic.
**Done when**: round-trip tests of every message; another protocol
number refused with its words; an over-long line closes that client only;
an unknown request answered `unknown_request`; unknown fields ignored.
**Size**: M

## 10. The background process and `hocus-owl status`

**What**: `hocus-owl-daemon`: the lock with its PID, configuration at
start and on SIGHUP, each store opened and recovered, one writer thread
per store, the socket served (`status`, `gesture`, `undo`, `subscribe`),
`changed` pushed after commits, SIGTERM, an account's error kept to that
account; `hocus-owl status` (and `check`). Integration tests start the
binaries built by `cargo programs` in a sandbox.
**Done when**: the spec's section 4 and 5 tests pass (second daemon
refused naming the PID, restart after kill -9, a broken store leaves the
other account working, a subscriber woken within 100 ms, two clients in
one journal); the pull request shows `hocus-owl status` on a store of
invented mail.
**Size**: L

## 11. Test bench: a private Dovecot and the Gmail gate

**What**: `owl-bench` starts an unprivileged Dovecot per test (2.3 or
2.4 configuration from its version, a free port, a user, special-use
mailboxes, QRESYNC hidden on demand); seeds fixture mail and plays "the
phone" through `doveadm`; a first fixture folder of our own with its
`SOURCE`; the Gmail gate (`OWL_TEST_GMAIL`, `#[ignore]`d tests, excluded
from `--profile ci`). Reread spike 8's Dovecot setup.
**Done when**: a test starts Dovecot, seeds three mails, sees them by a
raw `LOGIN`/`SELECT` exchange, has "the phone" flag one, and stops it
leaving no process; QRESYNC hidden is absent from CAPABILITY; it passes in
CI (Ubuntu's Dovecot) and locally (Debian testing's); `cargo nextest
list --profile ci` holds no Gmail test.
**Size**: M

## 12. Test bench: the fault proxy

**What**: `owl-bench`'s proxy, in the test's process: cut now; cut after
the server's tagged answer to a chosen command, before the client gets
it; drop a command before the server; delay per direction; freeze; refuse
new connections or more than N; cut after a byte budget. Scripted per
test, with a record of what it did.
**Done when**: each fault is shown against the private Dovecot by a raw
IMAP exchange, among them a `UID MOVE` done on the server whose OK never
reached the client; the proxy's own tests run 20 times in a row under
load without a failure.
**Size**: M
