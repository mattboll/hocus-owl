# 0007 — async-imap's future: stay, and keep our own client as the fallback

Date: 2026-12-29 · Status: **approved** by the maintainer (2026-12-29, issue #262): the proposal below, (a) with (c) as the fallback

## Question

`owl-imap` talks IMAP through `async-imap` 0.12.0. The audit of
2026-12-17 found two "unmaintained" advisories that `deny.toml` ignores
because they come through it (chrono, pin-utils), and a large tree (796
packages, 56 names twice). Stay, move to another library, or write our
own narrow client on `imap-proto` or `imap-codec`?

## What we use of async-imap

Little. `owl-imap` already writes every command's text, reads every
answer as `imap-proto` types, runs IDLE itself (`session.rs`, `DONE`)
and writes APPEND's literal straight on the stream. From async-imap it
takes only (`grep -rn async_imap crates`: `connect.rs`, `session.rs`,
`fetch.rs`, `gesture.rs`; nothing in `owl-sync`):

- `Client::new`, the greeting (`read_response`), `login`, and
  `authenticate("XOAUTH2")` with its `Authenticator`;
- `Session::run_command` (the tag), `run_command_untagged` (`DONE`),
  `run_command_and_check_ok` (probe's `CAPABILITY`, `LOGOUT`),
  `read_response` (the framing: lines, `{n}` literals, `imap-proto`'s
  parser), `get_ref`/`get_mut` on our own stream (`Guarded`);
- `error::Error`, mapped to our kinds in `library_error`;
- the `imap-proto` re-export.

The commands, all ours: CAPABILITY, ENABLE (CONDSTORE, QRESYNC), LIST
(SPECIAL-USE), STATUS, EXAMINE, SELECT, UID FETCH (CHANGEDSINCE,
VANISHED, BODY.PEEK, X-GM-MSGID, X-GM-THRID, X-GM-LABELS), UID SEARCH
(X-GM-RAW, HEADER), NOOP, IDLE/DONE, GETQUOTAROOT, APPEND (APPENDLIMIT,
LITERAL+/-, UIDPLUS's APPENDUID), UID STORE (flags, ±X-GM-LABELS), UID
MOVE, UID COPY (COPYUID), UID EXPUNGE, LOGOUT. Not used: COMPRESS, ID,
async-imap's typed helpers (`fetch`, `idle`, `Fetch::internal_date`).

## The advisories

`deny.toml` ignores seven, all "unmaintained, no vulnerability". Two
concern async-imap; the other five do not (ttf-parser through
pdf-extract, rustybuzz through iced's resvg, zvariant, zbus_names and
zvariant_derive through accesskit_unix's zbus 5).

- **RUSTSEC-2026-0441, pin-utils** (2026-10-01): the repository was
  archived after 0.1.1. A few `macro_rules!` for pinning, finished
  code that parses nothing. A vulnerability is very unlikely and no
  fix would come. async-imap replaced it with `pin-project` on
  2026-11-05 (unreleased).
- **RUSTSEC-2026-0543, chrono** (2026-09-14): soft-deprecated upstream
  (chronotope/chrono#1768); jiff or time recommended. async-imap only
  parses INTERNALDATE with it, in a helper we do not call; it moved to
  jiff on 2026-12-16 (unreleased). **But chrono is not "only through
  async-imap"**, as `deny.toml` says: six of our crates (owl-bench,
  owl-compose, owl-daemon, owl-mcp, owl-sync, owl-window) and rmcp use it
  directly (`cargo tree -i chrono`), and ours parse untrusted text with
  it (`parse_from_rfc2822`, `parse_from_str`: mail dates). That is where
  a future chrono flaw would matter; leaving async-imap ends nothing.

## Options

**(a) Stay on async-imap.** Maintained: 0.12.0 on 2026-09-30, 16
commits since, the last on 2026-12-16 (chrono→jiff, pin-utils→
pin-project, thiserror 1→2, a panic on a failed IDLE removed,
`forbid(unsafe_code)`). Delta Chat's library, Apache-2.0/MIT.
*Cost*: take 0.13 when it comes; its breaking changes touch what we use
lightly (`Error::No`/`Bad` keep the status: `library_error`), half a
day with our Dovecot tests. *Risk*: it still pulls `stop-token` 0.7
(last release 2022-01-19), which brings async-channel 1.9 and
event-listener 2.5; the next "unmaintained" notice may be there. It ends
pin-utils' advisory, not chrono's.

**(b) Another library, no fork.** None is better today:
- `io-imap` (pimalaya, MIT/Apache-2.0, 0.12.0 on 2026-11-19): built on
  `imap-codec` 2.0.0-alpha and a new "io-free" runtime; the project was
  renamed and moved this year (`imap-client` archived on GitHub,
  2026-05-17); optional chrono too. API churn, young.
- `imap-next` (duesee, MIT/Apache-2.0, 0.3.4 on 2026-02-18, no commit
  since): stalled.
- `imap` (jonhoo, MIT/Apache-2.0): blocking (our event loop never
  blocks), 3.0.0-alpha.15 on 2025-02-08.
- Any move off `imap-proto` means rewriting how we read every answer
  (`fetch.rs`, `session.rs`, `gesture.rs`, about 2,600 lines), and
  `imap-codec` knows no Gmail attribute: GitHub's code search finds no
  `X-GM-LABELS` in it, against `imap-proto`'s `src/gmail.rs`.
*Cost*: a sprint and more, for no fewer dependencies. *Risk*: Gmail
attributes and quirks to re-learn.

**(c) Our own narrow client on `imap-proto`.** Replaces only the list
above: a tag counter, a reader that buffers until `imap-proto` parses a
whole response (lines and `{n}` literals), the greeting, LOGIN (quoted
strings) and AUTHENTICATE XOAUTH2 (its continuation and Gmail's error
body), and our own error enum. About 300–500 lines with tests, one
ticket (M); the Dovecot tests already cover every command. `imap-proto`
is maintained (0.17.0 on 2026-09-28, commits on 2026-12-16, djc,
MIT/Apache-2.0). Drops async-imap, stop-token, async-channel 1.9,
event-listener 2.5 and pin-project. *Risk*: framing bugs (large
FETCH bodies, literals cut across reads); async-imap rewrote its own
buffer on 2026-12-09, which says it is subtle. On `imap-codec` instead:
the rewrite of (b), so no.

## Duplicate crates

Measured on `sprint/14`, 2026-12-29: `Cargo.lock` holds 801 packages,
70 names in two or more versions (every platform, Windows and macOS
included). What Linux builds (`cargo tree -d -e normal,build,dev
--target x86_64-unknown-linux-gnu`): 645 packages, 49 names.

- **Only through async-imap**: async-channel 1.9 and event-listener 2.5
  (both via stop-token). 2 of 49.
- **Shared with others**: base64 0.23 (also lettre, pem) and thiserror 1
  (also iced's calloop 0.13 and smithay-client-toolkit 0.19). Leaving
  async-imap removes neither; async-imap's main already moved to
  thiserror 2.
- **Not in async-imap's tree**: the other 45, by name the window's
  stack (read-fonts ×3, skrifa ×3, font-types, kurbo ×3, harfrust,
  euclid, calloop, smithay-client-toolkit, png, gif, zune-*,
  guillotiere), the crypto crates in their 0.10→0.11 move (aes, cbc,
  cipher, digest, sha2, md-5, block-buffer…), zbus 5 and 6, and the
  usual (rand, getrandom, hashbrown, bitflags, rustix, syn 2 and 3…).
  `syn` 2/3 and `nom` 8 appear under async-imap too but are not its
  doing.

## Proposal (approved)

**(a)**: stay, take async-imap's next release (ends the pin-utils
advisory, removes thiserror 1 from its side), and keep **(c)** as the
known fallback. (c) is small because `owl-imap` already does the work;
it becomes the plan if async-imap goes a year without a release, if a
flaw in it or stop-token has no fix, or if 0.13 breaks what we use.
Separately: correct chrono's reason in `deny.toml` (our own crates use
it), and decide whether our crates move to jiff; that, not async-imap,
ends RUSTSEC-2026-0543.

The maintainer chose this on 2026-12-29: stay on async-imap and take its
next release; our own narrow client on `imap-proto` is taken if
async-imap goes a year without a release, a flaw goes unfixed, or 0.13
breaks what we use. chrono's reason in `deny.toml` is corrected in
Sprint 14's cleanup; the move to jiff stays open.

## Evidence

- https://crates.io/crates/async-imap and
  https://github.com/async-email/async-imap/commits/main (read
  2026-12-29)
- https://rustsec.org/advisories/RUSTSEC-2026-0441 ,
  https://rustsec.org/advisories/RUSTSEC-2026-0543 ,
  https://github.com/chronotope/chrono/issues/1768
- https://crates.io/crates/imap-proto , https://github.com/djc/imap-proto
- https://crates.io/crates/imap-codec (1.0.0 on 2023-08-22, 2.0.0-alpha.10
  on 2026-11-02), https://github.com/duesee/imap-codec
- https://github.com/pimalaya/io-imap , https://github.com/duesee/imap-next ,
  https://github.com/jonhoo/rust-imap , https://crates.io/crates/stop-token
