# hocus-owl

A mail client for Linux: simple, beautiful, fast, and not magic. It keeps
a full copy of each account on the computer, shows facts rather than
guesses, and offers every gesture both to its user and to their own
agents, through an MCP server. Free and open source (MIT). It belongs to
the [Hocuspanda](https://github.com/mattboll/hocus-panda) family but
does not depend on it: any desktop will do.

**Status: design.** Nothing is coded yet. Nothing is coded before its
mockup and its spec are approved.

## What is here

- [docs/needs.md](docs/needs.md): the needs and the scenarios (S1–S34),
  which become acceptance criteria.
- [docs/pitfalls-sync.md](docs/pitfalls-sync.md): what goes wrong when
  syncing mail (IMAP, Gmail), each with its evidence, its rule and its
  test.
- [docs/pitfalls-content.md](docs/pitfalls-content.md): what goes wrong
  with mail content (MIME, HTML, addresses, attachments, security).
- [docs/decisions/](docs/decisions/): the decisions, one note each.
- [mockups/index.html](mockups/index.html): the interactive mockup,
  self-contained; open it in a browser. Its scenario switcher plays
  S1–S34, and marks which scenarios Sprint 5 (the window: reading)
  delivers and which come later. People, companies and projects in it
  are invented. It calls the application "hocus-owl" until its
  displayed name is chosen.

## Principles

- **Accounts always apart.** No unified inbox.
- **The server is the truth.** Every state the client sets is a real
  server state that the phone sees.
- **No AI in the client.** It shows facts (headers, the user's rules)
  and offers every gesture to the user and to agents through MCP;
  agents never send and never delete.
- **Safety before features.** Read-only first; reversible actions only;
  never delete on the server (except a draft the user discards); never
  send without the user's gesture.

## Your agents

hocus-owl's MCP server is `hocus-owl mcp --agent NAME`: it reads what
each account's settings let agents read (in "Régler <compte>"), and
changes nothing. To plug an agent in, run this line
yourself, in the agent's own folder (project scope: no other Claude Code
session gets the tools), with the absolute path of `hocus-owl`:
`/usr/bin/hocus-owl` once the package is installed. hocus-owl never runs
it, and never writes Claude Code's files.

```sh
claude mcp add hocus-owl --scope project -- /usr/bin/hocus-owl mcp --agent secretary
```
