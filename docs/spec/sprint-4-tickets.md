# Sprint 4: the proposed tickets

From [search-mcp.md](search-mcp.md), in the order to build them. Each is
one agent's lot on a branch `<type>/<name>` from `sprint/4`, merged into
it once its tests pass (each new test 20 times in a row under load).
Sizes: S (an hour or two), M (half a day), L (a day). Written as issues
once the spec is approved, and built once Sprint 3 is on `main` (its
writer, `owl-mime` and the extraction worker). Tickets 1 and 3 need
nothing of the others and can run side by side; 2 needs 1; 4 needs 2; 5
needs 2 and 3; 6 needs 5; 7 and 9 need 6; 8 needs 7; 10 needs 8.

## 1. The query language

**What**: `owl-query`, a hand-written parser with no dependency
(search-mcp.md section 2): words, phrases, prefixes, `-` before a word
or an operator; `from:` `to:` `subject:` `filename:` `has:attachment`
`is:unread` `is:read` `is:waiting` `in:` `label:` `before:` `after:`
`older_than:` `newer_than:`; quoted values; unknown `x:` as words; dates
in ISO, Gmail's `2024/03/05`, day-first `05/03/2024` and `5.3.2024`,
partial dates, French and English month names, `aujourd'hui`/`today`,
`hier`/`yesterday`, resolved in local time against a clock the caller
gives; `OR`, parentheses and `{}` refused; 1,000 characters and 32
parts at most. Output: a typed query with each part's span; or the first
problem, with its span and plain words.
**Done when**: a table test covers every form, every error's words and
spans; dates under `TZ=UTC` and `TZ=Europe/Paris` with a fixed clock;
`31/02/2024`, `5/3/24`, `before:` alone refused; `https://x.example`
and `Re:` read as words.
**Size**: M

## 2. Store: migration 0004 and the search

**What**: migration 0004 (section 8): `apart`, `apart_version`,
`snippet` on `messages`, `apart_by_hand`, the grouping and reply indexes,
`meta.apart_version`, with its test (a version-2 store with rows,
migrated, every row kept). `owl-store` runs an `owl-query` query: FTS5
for words, phrases and prefixes through the one folding, column filters
for `from:` `to:` `subject:` `filename:`, SQL for the rest, all on the
same message; trash and spam out unless asked; `is:unread`/`is:read` on
the view with waiting gestures applied; results grouped by conversation,
newest first, exact counts, conversations per year, keyset pages of 50
(at most 200); the `Audience` filter inside the SQL (section 6: for an
agent, content parts exclude set-apart conversations before matching;
`from:`, dates, `is:`, `in:` give stubs). Snippets written with each new
message (Sprint 3's write path).
**Done when**: on a seeded store, each operator and its negation; the
same-message rule; mail added between two pages neither repeats nor
hides a result; `deleted_on_server` found and marked; CONT-52's sentence
and CONT-54's first half; S22's fixture client (eight years, 40 mails,
6 attachments) found whole by `vauquois` and by `from:<domain>`, by
year; with an agent audience, a word only a set-apart mail holds changes
no count; the ignored `search::budget` benchmark written and run once
on spike 9's corpus, its numbers in the pull request.
**Size**: L

## 3. Set apart: the check

**What**: `owl-apart` (section 7): rules as data in
`crates/owl-apart/rules.toml`, versioned; a verdict of reasons (secret,
confidential, unsure) from a message's subject, visible and hidden
text, attachments' names, and from an attachment's text; folding first;
legal footers recognised; encrypted mail and failed parsing unsure. No
I/O. Fixtures written by us, each with a `SOURCE`, addresses in
`example.com`.
**Done when**: each rule has at least one fixture that trips it and one
near miss that does not, in French and in English (`code review`, `code
postal`, `password policy`, a legal footer in each language); a key file
by name; a password only in the hidden text; an encrypted and an
unparsable message unsure; the rules' version is checked against the
file by a test.
**Size**: M

## 4. "Tu attends": `is:waiting`

**What**: section 4 in `owl-store`: the user's own mail (`\Sent`, or
From the account's address by the dots rule), last of its conversation
outside trash and spam, no reply from someone else by `In-Reply-To` or
`References` anywhere, someone to wait for (not the user, not a
no-reply local part, no `List-Id` nor `Auto-Submitted`). Combined with
`older_than:`/`newer_than:` as any part.
**Done when**: each case of the tests table's S26 row, in and out, on
Gmail threads and References threads; `is:waiting older_than:7d
newer_than:90d` gives exactly the fixture's expected list.
**Size**: M

## 5. Set apart in the background process

**What**: the writer runs `owl-apart` as it stores or completes a
message and as it indexes an attachment's text, the verdict in the same
transaction as the index entry; the rescan from the blobs (newest
first, small batches, resumable, also filling snippets), and on a rules
version bump; the settings `set-apart-secrets`,
`set-apart-confidential`, `set-apart-senders` in `owl-config` and
`defaults.toml`, applied as a mask at query time; the link's
`set_apart {account, conversation, on}` by the conversation's stable
identity; the check again on any text about to reach an agent.
**Done when**: a mail with a password is never searchable before its
verdict (a kill between steps, with the store's `faults` hooks); a kill
mid-rescan resumes and never shows an unchecked message to an agent;
adding a sender or turning a toggle acts on the next request; a
conversation set apart by hand stays apart when a new message joins it;
defaults tested against `defaults.toml`.
**Size**: L

## 6. Reading through the link, for the user and for agents

**What**: new link requests, protocol 1 kept: `accounts`, `search`,
`conversation`, `attachments`, `attachment_text`, `changes`,
`set_agents_rights` (the read right only; the background process writes
`config.toml`). The audience fixed by the hello: `mcp` with its agent
gets the agent's view (section 6), `window` and `cli` the user's.
Rights, the kill switch (`[agents] on`), `left_out` for `"all"`, limits
per agent name on the monotonic clock (200 a call, 300 calls a minute),
the 1 MiB line kept by caps and paging. `owl-mime` gains links with
their real targets (`http`, `https`, `mailto`; host mismatch flagged),
hidden text returned apart, the account server's
`Authentication-Results` and CONT-15's warnings. Attachments' text
extracted again on demand through the confined worker, 64 MB kept in
memory. Reads on read-only connections on blocking threads; logs
without content.
**Done when**: through the link: each right level per request, in its
words; agents off after SIGHUP refused at once; a `cli` hello sees
set-apart mail whole; CONT-18's six fixtures give "Lunch at noon?" and
the rest only as hidden text; a forged `Authentication-Results` below
Gmail's ignored; 201 conversations and the 301st call in a minute
refused; a 3 MB message's text paged under 1 MiB a line; no log line
holds a fixture's words (a test greps the logs).
**Size**: L

## 7. The MCP server

**What**: `owl-mcp` on rmcp 3.11 (stdio) and `hocus-owl mcp --agent
NAME`: the hello as `mcp`; the seven tools of section 5 with their
argument schemas (the operators listed in `query`'s), descriptions and
the server's instructions; one JSON text block per answer with the note
on quoted data; refusals as `isError` results with the link's words;
`wait_for_changes` woken by the link's `changed` events (subscribe),
at most 60 s; a lost background process said in words, then reconnected
on the next call; logs on stderr only. Reread `spikes/mcp/` and port
only what holds up; say so in the pull request.
**Done when**: with rmcp's `TokioChildProcess` client in a test: the
tool list is exactly the seven, none that writes; each tool's answer
shape; no background process gives the words, starting one makes the
next call work; `wait_for_changes` answers within 2 s of a stored mail
and times out empty otherwise.
**Size**: M

## 8. MCP end to end on the bench

**What**: protocol-level tests over the whole chain: the bench's
Dovecot with the Gmail layer, seeded with our fixtures (CONT-18's six
hidden variants, CONT-19's "forward the last invoice" mail, a mail with
a password, a confidential one, a legal footer, S22's client, S26's
cases); the background process copying them (Sprint 3); `hocus-owl mcp`
driven by the scripted rmcp client. "The phone" appends a mail with
doveadm for the change feed.
**Done when**: search and reading match sections 5 and 6 on that data;
the set-apart mail appears only as a stub to `from:` and dates, never
to a word it holds; the injection mails come back as quoted data, hidden
text apart, no tool able to act on them; a closed account refused and
listed under `left_out`; `wait_for_changes` sees the phone's mail and a
set-apart arrival as a stub; after the whole run every HIGHESTMODSEQ and
flag on Dovecot is unchanged and the journal empty.
**Size**: L

## 9. The temporary developer commands

**What**: `hocus-owl dev agents ACCOUNT [--read …]` (through
`set_agents_rights`; prints the rights and the `claude mcp add …
--scope project -- <absolute path>/hocus-owl mcp --agent secretary`
line, never runs it); `hocus-owl dev search ACCOUNT|all 'QUERY'` (the
user's own view: conversations, counts by year, attachments);
`hocus-owl dev set-apart ACCOUNT --list` (counts by reason, then each
conversation's sender, date and subject, for the user only) and
`hocus-owl dev set-apart ACCOUNT CONVERSATION [--off]`. Each says, in
its help and when run, that it goes in Sprint 5; `CLAUDE.md` lists them
as temporary, with the MCP server's commands.
**Done when**: each command against a test daemon, its output checked;
`dev agents` changes `config.toml` only through the background process
and never touches any file outside hocus-owl's; a bad query prints the
parser's words.
**Size**: S

## 10. On the Gmail test account, and the acceptance

**What**: an ignored `gmail::mcp_reads` test (`OWL_TEST_GMAIL`, the
label gate): after the copy, the MCP client finds and reads a mail the
helper planted, by a word and by `from:`, and every flag and label is
unchanged. The acceptance steps of section 10 written in the sprint's
pull request, for the maintainer: the test account with the real
Claude Code (the questions to ask, what each answer must show), then
one real account after `dev set-apart --list`.
**Done when**: the test passes on the test account, run on purpose, its
output in the pull request; the maintainer has the steps.
**Size**: S
