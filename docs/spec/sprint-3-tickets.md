# Sprint 3: the proposed tickets

From [copy.md](copy.md), in the order to build them. Each is one agent's
lot on a branch `<type>/<name>` from `sprint/3`, merged into it once its
tests pass (each new test 20 times in a row under load). Sizes: S (an
hour or two), M (half a day), L (a day). Written as issues once the spec
is approved.

## 1. The read-only IMAP client

**What**: `owl-imap` on async-imap: TCP with keepalive, rustls with the
system's certificates, plaintext to loopback only; the closed
`ReadSession` (copy.md section 3); the wire guard on every written byte;
`ENABLE` of CONDSTORE, QRESYNC and UTF8=ACCEPT where offered; a modified
UTF-7 codec; Gmail's FETCH items (`X-GM-MSGID`, `X-GM-THRID`,
`X-GM-LABELS`), `MODSEQ`, ESEARCH; the error enum (SYNC-52); the verbs
sent and refused, counted. First, feed async-imap's parser Gmail's
documented FETCH lines and ESEARCH answers (fixtures written by us): if
it cannot read them, stop and report, for the switch to imap-next.
**Done when**: the guard's table test refuses every changing verb (in
lowercase, after a literal, `BODY[` without `.PEEK`, sequence-number
fetches) and passes the allowed ones; against the bench's Dovecot, a
session lists, examines, fetches headers and bodies and idles, through
the fault proxy; every mailbox's HIGHESTMODSEQ and every flag are equal
before and after; Gmail's FETCH fixtures and labels `Projets/Été`, `a/b/c`
parse.
**Size**: L

## 2. Test bench: a Gmail-mode responder and a fake GNOME accounts

**What**: in `owl-bench`, a scripted IMAP responder in the test's
process speaking only copy.md section 3's verbs: `X-GM-EXT-1`, `\All`
with labels as views, Trash and Junk apart, `X-GM-MSGID`/`THRID`/`LABELS`,
MODSEQ and CHANGEDSINCE, ESEARCH, IDLE, UIDVALIDITY bumps keeping
`X-GM-MSGID`, localised names (French, German `[Google Mail]`), All Mail
hidden, a folder limit, XOAUTH2 with Gmail's JSON refusal, the
bandwidth-limit and "too many connections" texts; it logs every command
and fails the test on any other verb; "the phone" acts on it from the
test. A fake `org.gnome.OnlineAccounts` on the bench's private bus:
accounts with dotted identities, Mail on or off, `AttentionNeeded`,
tokens with a lifetime the responder accepts or refuses.
**Done when**: the responder's own tests, through raw exchanges (no
`owl-imap`), show each behaviour above and a refused `STORE`; the fake
GOA answers `GetAccessToken` and its error cases on the private bus
only; both run 20 times in a row under load.
**Size**: L

## 3. Signing in: GNOME's accounts, app passwords, plain words

**What**: `owl-secrets`' `GoaSignIn` replaces the stub (copy.md section
5): finding the account by id then by the dots rule, the checks, the
token with its monotonic expiry, a new token 5 minutes before it ends;
`owl-imap`'s `AUTHENTICATE XOAUTH2` (its error challenge answered empty)
and `LOGIN` for app passwords; one new token after a refusal, then
*needs sign-in*, never a loop; section 5's table of outcomes and words.
**Done when**: on the fakes, each row of the table gives its outcome
and words; a refused token gives one retry then *needs sign-in* and no
further login (the responder's log); an expiring token is renewed with
no visible error; no token, password or address in the logs.
**Size**: M

## 4. Store: migration 0002

**What**: `owl-store`'s second migration (copy.md section 12):
`messages` rebuilt by SQLite's procedure for header-only rows (every row
and id kept), the new columns and tables (`refs`, `threads`,
`transfers`, `sync_state`), `mailboxes`' checkpoints, `visible_version`;
the new calls: put headers, complete a header-only message (index entry
replaced in one transaction), mark a location gone, re-map UIDs, the
ledger's reserve and settle and its rolling sum, the copy's queue;
adopting fetch-logged blobs at start.
**Done when**: a v1 store with rows migrates with every row, id and
index entry kept; a header-only message is found by subject and sender,
then by a body word once completed, never twice; a kill between a
blob's fetch-log row and its completion is adopted at restart without a
fetch; the ledger's 24-hour sum is right across a restart.
**Size**: M

## 5. Messages: parsing and visible text

**What**: `owl-mime`: mail-parser (`full_encoding`) and chardetng to
what the store keeps (copy.md section 8): headers, threading ids,
addresses, the date and its source, damage flags, attachments (RFC 8621
plus named inline parts, decoded names, nested messages), visible text
(html5ever, inline styles and simple `<style>` rules, html2text),
hidden characters counted; panics caught. Port only what holds from
`spikes/mcp/src/visible.rs`, after a reread.
**Done when**: CONT-18's six variants give only "Lunch at noon?";
CONT-20 to CONT-26 and CONT-41 to CONT-44's tests pass on our fixtures
and mail-parser's RFC 8621 ones; jsmime's tables pass as data (MIT
notice kept); a message without a Date header is dated `internal`.
**Size**: L

## 6. Conversations

**What**: in `owl-sync`, threads on Gmail from `X-GM-THRID`; elsewhere
incremental References threading (JWZ, RFC 5256) with placeholders, no
loops, merges, and the subject fallback with CONT-50's prefixes as
data, its conditions and its stop-list.
**Done when**: SYNC-85's case (two `X-GM-THRID`: two conversations);
CONT-49's four messages one thread, A removed leaving B and C under a
placeholder, a loop without a hang; CONT-50's three cases.
**Size**: M

## 7. The first copy

**What**: `owl-sync`'s copy (copy.md section 6): mailboxes by
special-use, the survey and its facts, phase 1 by UID ranges newest
first with its checkpoint, phases 2 and 3 newest first in batches of
200 messages or 20 MB, the rolling budget from the ledger (reserve
before, settle after), `limited` and Gmail's own limits, pause and
resume kept across restarts, resuming after a kill, UIDVALIDITY
re-mapped (by `X-GM-MSGID`, else by content), All Mail hidden and the
folder limit warned, disk full paused, the daily quota. A test clock
(feature `test-clock`, tests only).
**Done when**: copy.md section 13's rows for SYNC-02, SYNC-08, SYNC-10,
SYNC-30, SYNC-50 and S30 pass on Dovecot through the proxy and on the
responder: every rolling window under a scaled budget; 20 random kills
end byte-identical with at most 1.05 × the mailbox's bytes and no
durable message fetched twice; HIGHESTMODSEQ and flags unchanged.
**Size**: L

## 8. Keeping up

**What**: the watch and work connections (copy.md section 7): IDLE on
INBOX renewed every 25 minutes, catch-ups by UIDNEXT, CHANGEDSINCE and
UID enumeration (VANISHED with QRESYNC), their schedule, the full
reread at start and after a break, `deleted_on_server` and lost labels,
reconnection with backoff and jitter, suspend detection, heartbeats,
renewal before the token's expiry, "too many connections", the three
modes, pause; accounts independent.
**Done when**: copy.md section 13's rows for SYNC-01, SYNC-31,
SYNC-32, SYNC-33, SYNC-51, SYNC-52, SYNC-60, SYNC-61, SYNC-70, S2, S3
and S23 pass; a new mail on Dovecot is stored within 5 s of its arrival
in IDLE; HIGHESTMODSEQ and flags unchanged after an hour of simulated
keeping up.
**Size**: L

## 9. The background process syncs, and says so

**What**: `owl-daemon` runs one `owl-sync` per account with its writer
thread; the link's `sync` object in `status` and the `sync` event (at
most once a second), and the requests `add_account`, `start_copy`,
`copy` (pause, resume), keeping protocol 1; the two configuration keys
in `defaults.toml`; `hocus-owl status` in plain words, `--json`,
`--wire`; `hocus-owl copy pause|resume`.
**Done when**: on Dovecot and the responder, `status` follows a copy
through `waiting_to_start`, `copying` (each phase), `limited`,
`paused`, `up_to_date`, `offline`, `needs_sign_in`, each with its
words; a subscriber gets `sync` events; `--wire` shows zero refusals
after a copy; the pull request shows `hocus-owl status` mid-copy.
**Size**: M

## 10. The temporary developer command to add an account

**What**: `hocus-owl dev add-account` (copy.md section 11): GNOME's
accounts by the dots rule or an app password read without echo; the
survey's facts printed; "Start the copy? [y/N]"; the line saying it goes
away in Sprint 5 for the window's "Ajouter un compte"; `CLAUDE.md`'s
commands updated, marked temporary.
**Done when**: in a sandbox with the fake GOA and the responder, both
ways add an account, print the facts and start the copy only on `y`;
no password in arguments or logs; a missing GOA account is explained
with what to do.
**Size**: S

## 11. Attachments' text

**What**: `owl-extract` (`hocus-owl-extract`) with spike 10's limits
(copy.md section 8): rlimits, wall clock, empty environment, network
namespace where allowed, 50 MB in, 2 MB out, zip checks; PDF, DOCX,
PPTX, ODT, XLSX, ODS, text, HTML; the daemon's queue, one worker at a
time at low priority, each outcome stored as the attachment's status.
Reread `spikes/store/src/bin/extract.rs` first and port what holds.
**Done when**: spike 10's files (French PDF, DOCX, recursive PDF, zip
bomb, huge PNG) give their statuses and the mail stays found; the
extracted text is found by `energetique`; the daemon survives each.
**Size**: M

## 12. On the Gmail test account

**What**: the `gmail::` tests, `#[ignore]`d and never in CI (copy.md
section 13): the guard on the label `hocus-owl-test-account`, the
session's GOA token for that identity only; sign-in and the dots rule;
the copy under a 20 MB budget, killed twice; flags and labels unchanged;
a mail appended by the helper seen within 10 s; a label set by it seen;
a session past its token's expiry (its own test). The maintainer's steps
for the real account, in the pull request.
**Done when**: `OWL_TEST_GMAIL=… cargo nextest run --run-ignored only
gmail::` passes on the test account, run by the maintainer or with their
go; the pull request reports it; `cargo nextest list --profile ci` holds
no `gmail::` test.
**Size**: M
