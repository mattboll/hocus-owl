# 0005 — The MCP server: every gesture but sending and deleting, per account

Date: 2026-11-21 · Status: **approved** by the maintainer (2026-11-21), after the spikes of Sprint 1

## Question

What do agents (the user's assistant first) get through MCP: how they
connect, which tools, which rights, and how the user sees and undoes
what they did?

## What bears on it

- **No AI in the client** (needs §3): what needs understanding (triage,
  summaries, "you are asked for a signature", search by meaning) is the
  assistant's, outside the client. The client gives it the means.
- **The same gestures as the user's**, by hand or by MCP (needs S24,
  S25): read, search, label, archive, read/unread, later, mark important,
  drafts. **Agents never send and never delete**, drafts included (needs
  §6.3, §6.4).
- **Rights per account** (mockup S32): what agents may read (everything /
  everything but what is set apart / nothing) and do (read only / also
  drafts / also tidy: read, archive, labels, later, important).
- **Set apart** (needs S33): mails with a password or a code, marked
  confidential, from chosen senders, or set apart by hand; agents see
  their sender and date only. When unsure, a mail is set apart.
- **Visible and undoable**: an agent's gesture shows in the window as the
  user's would ("Ton assistante a rangé 4 conversations — Annuler"), and
  its drafts are marked "préparé par un agent (MCP)" (S24, S25).
- **Mail is hostile data** (CONT-18, CONT-19): hidden text, instructions
  addressed to the assistant, exfiltration through links.
- **No approval screens**: the user does not review agents' requests one
  by one; safety comes from what the tools cannot do, and from undo.

## Proposal

- **Transport: stdio.** The agent launches `hocus-owl mcp --agent NAME`
  (as Hocuspanda's `hocus mcp --agent NAME`). That process reads the store
  directly (read-only SQLite) and sends every change to the background
  service over its local socket (0004), so agents' gestures go through
  the one journal and the one undo. If the service is not running, the
  tool says so in plain words.
- **Built on rmcp** (the official Rust SDK, Apache-2.0).
- **Tools, read:**
  - `list_accounts`: names, colours, and the agent's rights on each.
  - `search(account, query, cursor?)`: the window's query language
    (words, `from:` `to:` `subject:` `has:attachment` `is:unread`
    `before:` `after:` `label:`), newest first, paged.
  - `read_conversation(account, id)`: each message's headers, its
    **visible** text (CONT-18), its attachments' names and sizes, its
    labels and states.
  - `read_attachment_text(account, id)`: the extracted text, capped
    (CONT-56).
  - `changes(account, cursor)`: what arrived, changed or left since a
    cursor, so an assistant that runs all the time does not re-read the
    mailbox. A long-poll variant (`wait_for_changes(cursor, timeout)`)
    lets it wake on new mail without polling [?: or MCP resource
    subscriptions, if the agents we target support them].
- **Tools, act** (each checked against the account's rights):
  - drafts: `create_draft` (new, or a reply to a conversation),
    `update_draft` (only drafts an agent created, and not after the user
    edited them);
  - tidy: `mark_read`, `mark_unread`, `archive`, `move_to_inbox`,
    `add_label`, `remove_label`, `later(until)`, `mark_important`,
    `unmark_important`.
  - No tool sends, deletes, empties, changes settings, adds an account,
    allows remote content, or fetches a URL.
- **Limits**: a tidy call acts on at most 200 conversations; an agent's
  gestures are rate-limited (for example 600 a minute); beyond, the tool
  answers "too many, slow down". A runaway agent is stopped from the
  window's settings ("Les agents (MCP)" → off), at once.
- **Set apart, enforced in the server, not in the agent**: a set-apart
  mail appears with `{id, from, date, set_apart: true}` and nothing else;
  its subject, text, attachments' names and text never match a search
  (otherwise a hit would reveal a word it contains); only `from:` and the
  dates find it.
- **Mail as data**: every text returned is wrapped as quoted data with
  its provenance (account, sender, whether SPF/DKIM/DMARC passed);
  hidden text is never mixed with the visible text: it is returned in a
  separate field labelled as hidden (decided by the maintainer,
  2026-11-21; CONT-18); links are returned with their real targets.
- **Agents' drafts**: stay in the account of the thread they answer
  (CONT-01); a recipient absent from the thread, a link or an image not in
  the thread are highlighted in the window when the user opens the draft
  (CONT-19). The user sends; the agent cannot.
- **The record**: each agent gesture is an entry of the journal (0002)
  with the agent's name, the tool, its arguments and the server's answer.
  The window does not show a journal (needs: removed), but the undo of
  the last gesture names the agent, and the record is kept for
  diagnosis.

Confidence: high for the shape (it follows the needs and the mockup
closely, and spike 11 built it); medium-high for the change feed: the
long-poll works (spike 11), its behaviour inside the real assistant's
client over hours is still to see.

## What spike 11 showed (2026-11-21)

Report: [docs/spikes/11-mcp.md](../spikes/11-mcp.md). On rmcp 3.11, stdio,
a store of invented mail, seven protocol-level checks:

- The 13 tools above (minus `mark_important`, `remove_label`,
  `read_attachment_text`, same pattern) keep each account's rights;
  refusals come back as tool results with `isError` and plain words that
  say which setting to change.
- **Set apart, settled:** any word, `subject:`, `to:`, `label:` or
  `has:attachment` excludes set-apart mail before matching; `from:` and
  dates (and the states `is:` and `in:`) find it as a stub: id, sender,
  date.
- **Hidden text, settled:** only the visible text is indexed and returned
  as `visible_text`; the rest comes under `hidden_from_the_user` with a
  warning (CONT-18's six fixtures). The product takes visibility from the
  renderer's layout (0003); the spike read inline styles.
- **CONT-19, settled:** no forwarding tool exists; a draft adding a
  recipient or a link absent from the conversation comes back with
  `recipients_not_in_the_conversation` and `links_not_in_the_conversation`,
  which the window highlights. For a new message, every recipient the
  account never exchanged with is flagged.
- **Journal:** each entry carries its own undo (the states before, or the
  draft to remove), so the window's Annuler is generic and names the
  agent ("Undone: archive by secrétaire").
- **Change feed:** `wait_for_changes` woke 110 ms after another process
  stored a mail (100 ms polling). With the background service as the one
  writer, it will push instead of poll.
- Still to do with the maintainer: the real Claude Code end to end (the
  report gives the steps).

## Why

- **stdio** is what every MCP client supports, needs no port and no
  token, and the agent's own sandbox decides who may launch it.
- **Reading the store directly, writing through the service** keeps one
  writer and one journal (0004), and lets the window show an agent's
  gesture the moment it happens.
- **The rights live in the server.** An instruction hidden in a mail can
  steer the assistant; it cannot give the assistant a tool the server
  does not offer (CONT-19).

## What would change it

- The assistant's MCP client supports resource subscriptions well → push
  new mail through them instead of `wait_for_changes`.
- The maintainer wants agents to send after his gesture elsewhere (for
  example a "send" he confirms in the assistant's channel) → a separate
  decision; not in the first version.
- Agents need several accounts in one call → `search` across accounts
  with "all" (the window's "Tous les comptes"), still per-account rights.

## Spikes that settle it

1. **The assistant end to end**: Claude Code with `hocus-owl mcp` against
   a fake store: search, read, create a draft, archive 4 newsletters; the
   window shows the toast with Annuler and the draft's marker.
2. **Injection fixtures**: CONT-18's six hidden variants and CONT-19's
   "forward the last invoice" mail; the returned text holds no hidden
   instruction, and the draft the assistant makes is highlighted if it
   adds a recipient.
3. **Set apart**: a mail with a password; `search` for a word it contains
   finds nothing; `read_conversation` returns sender and date only.
4. **Change feed**: an assistant left running for a day picks up new mail
   within seconds through `wait_for_changes`, without re-reading.

## Evidence

- rmcp 3.11.0, Apache-2.0 (crates.io, 2026-11-21); the official Rust
  SDK; stdio and streamable HTTP transports; tools, resources (with
  templates and subscriptions) and prompts
  ([rust-sdk](https://github.com/modelcontextprotocol/rust-sdk)). [V]
- Hocuspanda's `hocus mcp --agent NAME`: an MCP server on stdio per
  agent, its rights set in its Settings (Hocuspanda
  docs/design/mcp.md). [V]
- Hidden text and prompt injection: 0DIN's Gemini summary attack;
  EchoLeak, CVE-2025-32711 (CONT-18, CONT-19, CONT-05). [V]
