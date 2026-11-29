# Contributing to Hocus Owl

Thank you for looking. Hocus Owl handles people's mail, so it moves
carefully: everything is written down before it is coded, and every
change to a server is tested on a server of our own first.

## How work goes

1. **An issue first.** A bug, or an idea told as a need ("I want to find
   the mail a person sent me last spring"), not a solution. Say whether
   you want to work on it.
2. **A specification before code.** Each sprint has its specification in
   [docs/spec/](docs/spec/), and anything visible its mockup
   ([mockups/index.html](mockups/index.html)). Nothing is coded before
   they are approved; when the code and the specification disagree, the
   specification wins, and when it is unclear, ask.
3. **Tests.** Every pitfall of the catalogues
   ([sync](docs/pitfalls-sync.md), [content](docs/pitfalls-content.md))
   has its test before the feature that meets it. Tests run against a
   private Dovecot, D-Bus and keyring started per test, never against a
   real account. On Debian or Ubuntu:

   ```sh
   sudo apt install dovecot-core dovecot-imapd dbus-daemon gnome-keyring libfontconfig-dev
   cargo install --locked cargo-nextest cargo-deny cargo-machete
   cargo programs                      # the programs the tests start
   cargo nextest run --workspace       # each test in its own process
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo deny check
   ```

4. **Commits** in English, `area: what changes` (`owl-imap: refuse a
   STORE without UNCHANGEDSINCE`), each one building and passing its
   tests.
5. **Before a pull request**, the scan of what it adds: no secret, and no
   mail address but invented ones (`example.com`, `.example`). It needs
   [gitleaks](https://github.com/gitleaks/gitleaks) (Debian: `apt install
   gitleaks`); CI runs it too.

   ```sh
   packaging/scan.sh origin/main
   ```

[CLAUDE.md](CLAUDE.md) holds the project's rules and commands in detail;
it is written for AI agents working here, and reads well for people too.

## The rules that do not bend

From [docs/needs.md](docs/needs.md), section 6:

- Never delete on a server, never empty a folder (a draft the user
  discards is the one exception); never send without the user's own
  gesture.
- Read-only first; every change is a journal record, written before it
  is sent, with its undo.
- One process writes the local copy, the configuration and the keyring:
  the background process. Everything else asks it.
- Tests never touch a real account, the developer's keyring or session.
  Fixtures are written by hand, their addresses in `example.com` and
  `.example`; never commit a real mail.
- Dependencies under permissive licences only (see `deny.toml`); never
  copy code from GPL or MPL projects.

## What is not taken

- **AI in the client.** Hocus Owl shows facts and offers gestures; agents
  are the user's own, outside it, through the MCP server.
- **Agents that send or delete.** Agents read what the user lets them
  read and tidy what the user lets them tidy; sending and deleting stay
  the user's gestures.
- A unified inbox: accounts stay apart.

## Licence

Hocus Owl is under the MIT licence ([LICENSE](LICENSE)); what you
contribute is under it too.
