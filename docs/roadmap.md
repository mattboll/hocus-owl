# Roadmap

Where hocus-owl goes, sprint by sprint, and what the maintainer can do at
the end of each. Each sprint is a GitHub milestone; their due dates give
the order, not promises. A sprint's tickets are written once its spec is
approved, except Sprint 1's, written now.

## The goal: v1 for daily use

One window for every Gmail account, kept apart; a full local copy; a
simple search; quick triage with undo; writing without losing a draft;
a tray dot that says when there is mail and when it matters; and the
maintainer's own assistant reading, searching, tidying and preparing
drafts through MCP. No AI in the client. Then, opening it to others.

## The architecture, in one picture

```
Gmail (IMAP, SMTP) ──► sync engine ──► store: raw messages + SQLite (search)
                           ▲                 │            │
                           │                 ▼            ▼
                     gestures, drafts   the window    MCP server ──► the assistant
                     (journal, undo)    (iced)        (stdio)
```

One background process writes the store and talks to the servers; the
window and the MCP server read it and ask that process for gestures.

## The sprints

| Sprint | What it builds | Scenarios | At its end, the maintainer can… |
|---|---|---|---|
| 1. Spikes | Twelve experiments that settle decisions 0001–0006 | — | approve the decisions, from reports and screenshots (and score the HTML bake-off) |
| 2. Foundations | Workspace, CI, the store, the test bench (Dovecot, a fault-injecting proxy, the Gmail test account), accounts, the keyring | — | nothing visible yet; the base every later sprint stands on |
| 3. The copy | A full, resumable, read-only copy of an account, kept fresh by IDLE | S1, S2, S3, S23, S30 | add the test account, then a real one: a complete local backup, nothing changed on Gmail |
| 4. Search and MCP, read-only | Gmail-like search; the MCP server's reading tools; rights per account; set-apart mail | S21, S22, S26, S32, S33 | let the assistant read and search the real mail, read-only |
| 5. The window: reading | Accounts, list, folds, reader, search, the tray dot, account settings | S2, S8, S31, S32 | read every account in the window; triage still in Gmail |
| 6. Triage | Read, archive, folds archived at once, later, undo, important, agents' gestures | S8, S10, S12–S15, S24, S27–S29 | triage in the window, or have the assistant do it, with undo |
| 7. Writing (MVP) | New message, replies, forwards, local drafts, sending safely on Gmail with a 10 s undo | S17, S19, S20, S34 (drafts kept here, not on the server) | write and send from the window |
| — Pause | The maintainer uses it every day, run from the repository, before more is built (decided 2026-11-24: right after Sprint 7) | — | — |
| 8. Daily use | Notifications that close themselves, the package and the session's start, sign-in expiry, a send stuck told, `mailto:`, the owl's dot saying what is new, pruning (quiet hours dropped, 2026-11-25; the owl kept as it is, 2026-11-26) | S4, S5–S7, S9, S20, S34 | **v1: use it every day** |
| 9. Opening | The displayed name, Hocus Owl; other providers read and sent from (Gmail outside GNOME's accounts by an app password); the public repository; motion and polish: [opening](spec/opening.md) | S36, S37, S39 | let others install it, from the .deb |
| 10. Richer writing | What Sprint 7's MVP cut deferred (drafts on two devices, agents' drafts, recipients' suggestions, signatures; other servers for sending moved to Sprint 9), then signatures with an image or HTML, Gmail's send-as aliases, rich text in the mails written (#102, #103, #104): [richer writing](spec/richer-writing.md) | — | write as in Gmail's page: formatting, his real signature, his aliases |
| 11. Smoothness and polish | The window near idle while an account copies (#179) and the first copy's time measured and cut (#128); an empty inbox shown by a drawing (#159); double and triple click in the reader (#201); a long conversation opened on the mail to read (#202); the quoted history in each mail of a conversation folded (#203); the owl readable at 16 px on any bar, the amber token (#82); the Linux-only crates under a target cfg, for a later macOS build (#204): [smoothness](spec/smoothness.md) | S45–S49 | use it every day without the fan, the blanks and the small frictions; recognise the owl on his bar |
| Someday, maybe | Our own Google sign-in and Google's verification (#16), a Flatpak and Flathub (#147), both taken out of Sprint 9 on 2026-11-27; what was found is kept in [opening](spec/opening.md) section 9 | — | — |

Sprints 1 to 8 are on `main`. The maintainer accepted Sprints 6, 7 and
8 on 2026-11-26, after using them every day.

## The path to real mail

- Sprints 1–2: invented mail and the **test account** only.
- Sprint 3: the copy is tried on the test account, then on a real one:
  it is read-only, so nothing can change on the server.
- Sprints 4–5: the real accounts, read-only: the assistant and the window
  read them.
- Sprint 6 onwards: every gesture is tried on the test account first
  (needs §6.5), then the real accounts.

## The test bench

Existing tools rather than a fake server of our own:

- **Dovecot**, run by the tests, for standard IMAP (CONDSTORE, QRESYNC,
  IDLE, UIDPLUS, MOVE).
- **A fault-injecting TCP proxy** (toxiproxy, MIT) between the client and
  Dovecot or the SMTP server: cuts, delays, a connection dropped
  mid-command.
- **The Gmail test account** for what only Gmail does (labels,
  X-GM-MSGID/THRID, its snooze, its drafts), in tests run on purpose
  rather than on every push.
- A small scripted responder only when a pitfall cannot be reproduced
  otherwise, written then, for that case.

## What runs alongside

- **Hocuspanda #923**: the bell keeps only what still needs the user
  (transient notifications, cleared when the application opens). The
  client does not depend on it.
- **The mockup** follows each sprint's spec: the application's name
  (Hocus Owl, chosen on 2026-11-27, in its "Au Sprint 9" view),
  motion, the screens each sprint adds. Round 2 is Sprint 5's reference.
