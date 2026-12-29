# Decisions

One note per decision: the question, the options with their evidence,
the choice and why. A note is proposed, then approved by the maintainer;
an approved note changes only through a new note.

| Note | Question | Status |
|---|---|---|
| [0001](0001-language-and-ui.md) | Language and UI toolkit: Rust, and iced for the window | approved |
| [0002](0002-sync-protocol.md) | Sync: IMAP with Gmail's extensions for everything, drafts included | approved |
| [0003](0003-html-rendering.md) | The HTML reader: Blitz (WebKitGTK as the fallback); MPL-2.0 and LGPL accepted for unmodified dependencies | approved |
| [0004](0004-storage-and-search.md) | Storage and search: raw messages as files, SQLite, FTS5 (search on Enter) | approved |
| [0005](0005-mcp-server.md) | The MCP server: every gesture but sending and deleting, per account | approved |
| [0006](0006-sign-in.md) | Signing in: GNOME's accounts first, app passwords as the fallback, our OAuth client before a public release | approved |
| [0007](0007-async-imap.md) | async-imap's future: stay, our own client on `imap-proto` as the fallback | proposed |
