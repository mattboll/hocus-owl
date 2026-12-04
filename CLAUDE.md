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
  written before it is sent, with its undo. Drafts reach a server only
  where it has MOVE, UIDPLUS, `\Drafts` and `\Trash`: a replaced version
  is moved to the Trash, never `\Deleted` nor EXPUNGE (writing.md §4).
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
- Before each pull request, `packaging/scan.sh origin/main` (gitleaks
  and `packaging/scan-addresses.py` on the new commits; CI's `scan` job
  runs it too): no secret, no address but invented ones. A test address
  at a real provider's domain (Gmail's dots rule, a domain recognised by
  name) gets a local part beginning with `_`, which no one can own there
  (`packaging/scan-addresses.allow`). `packaging/scan.sh --all OUTDIR`
  scans everything that would become public (opening.md section 5.2).
  The package's crate licences need cargo-about (`cargo install --locked
  cargo-about --features cli`).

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

How each part works and is tested (the gestures, the sender, the bench and
its Gmail layer, SMTP, the MCP server, the window, the package, the Gmail
test account…) is in [docs/dev/reference.md](docs/dev/reference.md), one
`##` section per part: `grep -n '^## ' docs/dev/reference.md`, then read
that section only.

A crate's integration tests are one program, `tests/main.rs`, each test
file a module of it: a test is named `FILE::TEST`; select by name, never
with `--test FILE`. Run them with nextest (each test in its own process),
not `cargo test`. Tests run with `TZ=UTC` and `LANG=C.UTF-8`
(`.cargo/config.toml`). A test fails, never skips, when a program it
needs is missing (ours: `cargo programs`; the system's: Dovecot,
`dbus-daemon`, `gnome-keyring-daemon`). A test that fails by chance gets
an issue and a root fix. CI retries a failed test once so that the run
stays green, but nextest reports it FLAKY: `weekly-stress` (below) lists
the week's FLAKY tests from CI's logs, and each gets an issue too. While
working, run the tests of the crates you change; the full suite runs once, at the end of a lot.
After changing a program's sources, run `cargo programs` before the tests
that start it (`--workspace` builds them itself).

Stress runs are not part of a lot. Once a week, a timer runs
`~/github/hocus-panda-tools/weekly-stress hocus-owl`: every test file
changed in the last 7 days, 20 times in a row under load. Its report is in
`~/.local/state/hocus-owl/weekly-stress/`; each failure there gets an issue
and a root fix. Stress a test by hand only to reproduce a failure already
seen, or to show that its fix holds.

## Running a sprint

"Lance le sprint N" (run sprint N) makes this session the sprint's
coordinator. A coordinator does not code, and reads neither code nor
whole logs: its conversation grows by a few lines a ticket, and each
ticket's work stays in its own agent's.

1. **The tickets** are the open issues of the milestone "Sprint N — …"
   (`gh issue list --milestone "<its title>" --state open`), in the order
   and with the dependencies their bodies and
   `docs/spec/sprint-N-tickets.md` give. The branch is `sprint/N` from
   `main`; create it if it does not exist yet. A ticket
   whose spec (or mockup, for anything visible) is not approved is left
   out and named in the final summary.
2. **One fresh agent a ticket** (the Agent tool, `isolation: "worktree"`).
   Two at most at once, on tickets that neither depend on each other nor
   touch the same files, each with its own target dir in its brief:
   `CARGO_TARGET_DIR=~/github/hocus-owl-target-b` for the first,
   `~/github/hocus-owl-target` for the second. Its brief, about ten
   lines: the issue, the spec sections it cites, the files to start from,
   the branch `<type>/<short-name>` to take from `sprint/N`, and "follow
   CLAUDE.md (Workflow, Budget): the tests of the crates you change, the
   full suite once at the end; commit, do not push or merge; answer in
   five lines at most: what changed, the tests, what is left or doubtful."
3. **After each agent**: merge its branch `--no-ff` into `sprint/N`, push,
   and follow that push's CI (`gh run watch`, its result only). A test
   CI reports FLAKY or that fails by chance gets an issue the same day
   and a root fix. One line in the project's memory, then the next ticket. Issues are
   closed by the sprint's pull request, not by hand.
4. **Stop and ask the maintainer** when an agent is stuck, when a test
   fails and no one can say why, when a merged push's CI is red for
   another reason than a chance failure, when the spec does not say, and
   before anything public outside this repository. An agent that ran long
   left where it stands in its issue: one fresh agent continues from that
   note; if it stops again, ask.
5. **At the end**: every ticket merged and CI green, the sprint's pull
   request to `main` as Workflow says, with the sprint's acceptance doc
   (`docs/acceptance/sprint-N.md`), not merged (a sprint is done when
   the maintainer accepted it), and a summary to the maintainer, one line
   a ticket.

## Budget: context and agents

Every turn of an agent reads its whole conversation again: what it reads
early is paid at every later turn. The maintainer's weekly quota is the
limit, so:

- **Read narrowly.** Find with `grep -n`, then read about 40 lines around
  the hit (`sed -n A,Bp`, or Read with offset and limit). Never print a
  whole file over 300 lines. Never read `mockups/index.html` whole (3,800
  lines): grep the view or the words you need and read that block. A spec
  (`docs/spec/*.md`): the sections the ticket cites. Do not read again what
  this session already read and did not change.
- **Short outputs.** Pipe long command output through `tail -n 40` or
  `grep`; nextest prints its failures at the end.
- **One agent, one ticket.** A brief names the issue, the spec sections and
  the files to start from; it does not paste the spec. An agent stops when
  its ticket is merged; the next ticket gets a fresh agent. When a ticket
  runs long (a hundred commands or more), the agent writes where it stands
  in the issue and stops; a fresh agent continues from that note.

## Paths

Paths: configuration `$XDG_CONFIG_HOME/hocus-owl/config.toml`; an
account's store `$XDG_DATA_HOME/hocus-owl/<account id>/`; the socket
`$XDG_RUNTIME_DIR/hocus-owl/daemon.sock` (docs/spec/foundations.md).

Keep this file short: what every agent needs at every start. The rest goes
in docs/dev/reference.md.
