# Sprint 7: the proposed tickets

From [writing.md](writing.md), in the order to build them. Each is one
agent's lot on a branch `<type>/<name>` from `sprint/7`, merged into it
once its tests pass (each new test in a row under load, as `CLAUDE.md`
says). The maintainer answered the spec's choices on 2026-11-23; the
tickets follow his answers. Sizes: S (an hour or two), M (half a day), L (a day). Written as
issues once the spec is approved and the mockup's "Au Sprint 7" view
checked; built once Sprint 6 is on `main`. Every visible lot's merge
shows its screenshots beside the mockup's for the maintainer to judge.

Tickets 1, 3 and 4 need nothing of each other and can run side by
side; 2 needs 1; 5 needs 3 and 4; 6 needs 1, 3, 4 and 5; 7 needs 1, 3,
4 and 5; 8 needs 2 and 3; 9 needs 6 and 8; 10 needs 8; 11 needs 6, 7 and 10;
12 needs 9 and 10; 13 comes last.

## The MVP cut (2026-11-23)

The maintainer cut Sprint 7 to the minimum that lets him write and send
every day; the rest waits until after the pause that follows Sprint 7
(moved from after Sprint 8 on 2026-11-24).
Where this section and a ticket below disagree, this section wins.

**Deferred** (to Sprint 10, Richer writing):

- Drafts on Gmail: ticket 6 entirely, and the conflict sheet of
  ticket 11. Drafts stay on this machine, in the store (ticket 3
  already holds them); nothing is appended to Gmail's Drafts.
- Agents' drafts: ticket 9 entirely, and the agents' part of ticket 12
  (the marker line, "modifié par toi", the toast, the right "Aussi
  préparer des brouillons"). MCP stays read and triage.
- Servers other than Gmail for sending: no Sent copy of our own, no
  plain server's `unknown` asked at once, no SMTP settings; the guards'
  `append` (ticket 5) is not built.
- Recipients' suggestions: ticket 12's suggestions (CONT-57).
- In the composer: the attachment-word check, a dropped file,
  `mailto:` links (ticket 2's CONT-14 and ticket 11's), the signature
  (ticket 2's block, ticket 12's setting), the lines that say why a
  recipient is there ("tu étais en copie cachée"…) of tickets 2 and 10.

**Kept**: building a message (1), replies and forwards' recipients,
subject and references, and a forward's parts (2), the store (3), the
bench (4), the SMTP guard (5), the outbox's sender on Gmail with the
10 s hold, never twice, the check of Envoyés after a cut (7), the
link's drafts and outbox without the deferred parts (8), the composer
with the file chooser (10), Nouveau message, Répondre, À tous,
Transférer, Brouillons (local), the outbox bar (11), and the Gmail test
account's sending tests and acceptance (13). Ticket 12 is deferred
whole.

## 1. Building a message (`owl-compose`)

**What**: the new crate, no I/O: a draft (fields, text, quote,
attachments' bytes) to exact bytes with mail-builder (section 5):
From with its display name, To, Cc, never a `Bcc:` field, Message-ID
`<random@From domain>`, Date with the local offset, RFC 2047 words,
attachments' `filename*` and `name=`, quoted-printable or base64 only,
lines ≤ 78; `multipart/alternative` with the text as typed and its HTML
twin; the plain quote with `> ` and the HTML quote in Gmail's markup
through the reader's sanitizer (no `<style>`, `position`, `<link>`,
remote images unless loaded); `multipart/mixed` and `related`; the
attribution in French and English; the size and the 100 recipients
checked; `deny.toml` and the workspace's dependencies.
**Done when**: section 14's CONT-02 (bytes), CONT-33, CONT-34, CONT-39,
CONT-40 tests pass; a built message parsed back by `owl-mime` gives
the same fields, text and attachments.
**Size**: L

## 2. Replies and forwards (`owl-compose`)

**What**: section 3: who a reply, a reply-all and a forward go to (the
"me" set across accounts, `+tag`, case, gmail.com dots, Bcc'd, Reply-To
and List-Post, Mail-Followup-To), the lines that say why; the subject
(CONT-50's prefixes, the list `owl-sync` already holds, moved where
both crates read it); `In-Reply-To` and `References` trimmed under 998;
a forward's header block and its parts carried once (CONT-35); the
signature's block, never twice; `mailto:` read
(CONT-14).
**Done when**: section 14's CONT-02 (reply-all), CONT-03, CONT-04,
CONT-14, CONT-32, CONT-35 tests on our fixtures.
**Size**: M

## 3. Drafts and the outbox in the store: migration 0009

**What**: section 13 in `owl-store` and `owl-types`: `drafts`,
`draft_versions`, `draft_attachments`, `outbox` and its state enum,
`messages.draft`, `meta`'s `sent_copy`, `APPENDLIMIT`, `SIZE`; the
kinds `save_draft` and `discard_draft` (an agent's record cannot hold
the latter), origin `send`; saving a draft and its attachment blobs in
the writer; a newer `save_draft` cancelling the waiting one; our
versions recognised when the copy brings them back (Message-ID and
size); drafts kept out of conversations' counts, snippets, newest
dates, unread, search (but `in:drafts`) and MCP's `messages`; the
view with drafts and the outbox applied; the undo of a discard and of
an agent's `create_draft`.
**Done when**: a version-8 store with rows and Sprint 6 records
migrated, every row kept; a seeded conversation with a draft version
counts as before; the outbox's transitions refused when not in the
enum's graph; `discard_draft` unrecordable for an agent.
**Size**: L

## 4. The bench: an SMTP responder, and drafts in the Gmail layer

**What**: section 14's bench: the SMTP responder in `owl-bench` (TLS
with a test certificate, `SIZE`, `AUTH XOAUTH2` and `PLAIN`, a script
per step, the cut after the final dot with the message kept or not,
the record of lines and messages, a kept message saved into Sent by
`doveadm` in Gmail mode); the fault proxy in front of it; the Gmail
layer's APPEND to Drafts (`\Draft`, `APPENDUID`, a thread from the
references), `X-GM-RAW "rfc822msgid:"`, `\Deleted` + `EXPUNGE` in
Drafts leaving the message, "the phone" replacing a draft as the web
page does.
**Done when**: the bench's own tests drive each through a raw exchange
(SMTP and IMAP) and read the result back through Dovecot and the
layer's `FETCH`.
**Size**: M

## 5. The guards: APPEND, and SMTP

**What**: section 12: the gesture session's `append` (to `\Drafts`
with `(\Draft \Seen)`, to `\Sent` with `(\Seen)` on a `ClientSaves`
plain server, one literal under the limit, its bytes skipped); the new
crate `owl-smtp`: lettre's `AsyncSmtpConnection` over our stream, its
steps driven one by one, `AUTH XOAUTH2` or `PLAIN`, TLS only (465, or
587 with STARTTLS), and its guard against the record (MAIL FROM, RCPT,
DATA, the bytes' hash); `status --wire` counting SMTP verbs.
**Done when**: section 14's guard tests: every allowed form passes;
every refused one is never written and puts the account in `error`;
the copy's connection still refuses `APPEND`.
**Size**: M

## 6. Drafts on the server

**What**: section 4 in `owl-sync`'s sender: when to upload (30 s idle,
on close, larger drafts every 10 minutes, the day's 300 MB), a
version's Message-ID and references, the base read first, APPEND then
`UID MOVE` of the previous to `\Trash`, `checking` by marker after a
cut, quota and `APPENDLIMIT`; the successor taken, the conflict
raised and resolved three ways (flags carried), "supprimé ou envoyé
ailleurs"; the discard and its undo by re-upload; a plain server
without Drafts, Trash or UIDPLUS keeping drafts here.
**Done when**: section 14's SYNC-12, SYNC-13, SYNC-14, CONT-37, S16,
S17, discard and S30 (drafts) tests, on Dovecot and through the Gmail
layer.
**Size**: L

## 7. The outbox's sender

**What**: section 6 in `owl-sync` and the daemon: the hold on the
monotonic clock (held again after a restart), queued, submitting
through `owl-smtp`, deferred with backoff and 24 hours, accepted,
rejected with words, unknown after the final dot, checking Envoyés by
Message-ID for 5 minutes on Gmail, not found; a plain server's unknown
asked at once; the Sent copy (never on Gmail, an APPEND with `Bcc:`
elsewhere, retried apart, `ServerSaves` detected); the draft's versions
to `\Trash` once sent; `submitting` turned `unknown` at start; the
draft's base checked before submitting.
**Done when**: section 14's SYNC-11, SYNC-20, SYNC-21, SYNC-22,
SYNC-23, SYNC-24, CONT-38 and S30 (sends) tests pass against the
responder, on Dovecot and through the Gmail layer.
**Size**: L

## 8. The link: drafts and the outbox

**What**: section 12's table in `owl-link` and the daemon: `draft_open`
(fields resolved by `owl-compose`), `draft_save` at most once a second,
`draft_attach` (the file the user chose copied into the store; refused
on an `mcp` connection), `draft_attach_bytes` (an agent's file in
pieces of 512 KiB, 10 MB at most), `draft_attach_mail`, `draft_detach`,
`draft_close`, `draft_discard`, `draft_resolve`,
`send` (refused but on a `window` connection), `outbox` actions,
`set_account`'s `display_name`, `signature`, `smtp`; the `draft` and
`outbox` events; `undo` covering a discard, an agent's draft and a
held send; the configuration's new keys.
**Done when**: each request through the link on the bench with a
`window`, an `mcp` and a `cli` hello (`send` and `draft_discard`
refused to the last two); the events in order for a draft saved,
uploaded, in conflict, and a send held, cancelled, sent; an unknown
field still ignored (protocol 1).
**Size**: M

## 9. Agents' drafts through MCP

**What**: section 7 in `owl-mcp`: `create_draft` and `update_draft`,
their schemas, descriptions and answers, refusals in words;
attachments: a file given as base64 bytes and a name (10 MB at most,
handed to the daemon in pieces of 512 KiB), or an attachment of the
account's mail by id (refused on mail set apart), the draft's size
checked against the server's limit, never a path;
`read_conversation`'s `drafts`; the instructions' new sentence;
`list_accounts` saying the right in effect.
**Done when**: through rmcp's child-process client over the bench's
daemon: exactly eighteen tools, none that sends or discards; each tool
acts and the window's `undo` removes an agent's draft; section 14's
"Agents' attachments" test; each refusal's words.
**Size**: L

## 10. The window: the composer

**What**: section 2 in `owl-window`, as kit components (`Composer`,
`RecipientField`, the editor's history): De, À, Cc, Cci, Objet, the
text with our undo and redo by word, the signature, the folded quote,
attachments (the portal's file chooser, a dropped file), the foot's
states and buttons, Envoyer's checks and the attachment check's
question (section 5), the lines of section 3 ("tu étais en copie
cachée"…); `draft_save` paced;
Échap; the words in both catalogues.
**Done when**: through iced's simulator with a seeded store and a fake
link: section 14's window tests for the composer; screenshots of a new
message, a reply-all with a PDF and its quote unfolded, an incomplete
address, in both themes and languages, beside the mockup's.
**Size**: L

## 11. The window: places, entry points, the outbox, conflicts

**What**: section 8: Nouveau message and `c`, Brouillons and its rows'
chips, Boîte d'envoi while something waits, the reader's Répondre, À
tous, Transférer and "Répondre à <prénom>…", a message's own
"Répondre", the rows' "brouillon en cours", `mailto:` links, the keys
in the `?` sheet; section 6's outbox bar and its actions, `z` during
the hold, the conversation's "Ta réponse · <état>"; section 4's
conflict sheet (no versions panel: confirmed); the banners' counts.
**Done when**: through the simulator: each control's request in order;
the bar through every state on a fake link; the conflict sheet's three
answers; screenshots of Brouillons, the bar's states and the conflict
sheet beside the mockup's.
**Size**: M

## 12. The window: recipients' suggestions, agents' drafts, settings

**What**: section 2's suggestions (CONT-57): `owl-store`'s reader
query ranking the people this account wrote to, or who wrote and were
answered, by decayed weight, never bulk, list or "via" addresses, and
the list under À/Cc (↑ ↓, Enter, a click); section 7's marker line and
"modifié par toi" (nothing else marks what an agent added), the
agent's toast with "Ouvrir"; the settings' "Aussi préparer des
brouillons" (between the two existing rights), Nom affiché, Signature,
a plain server's Envoi and where its drafts live.
**Done when**: section 14's suggestions test on a seeded store; through
the simulator: the list's keys, an agent's draft opened shows its line
and sends like any draft; the right reaching an MCP client at its next
call; screenshots beside the mockup's.
**Size**: M

## 13. The Gmail test account, acceptance, cleanup

**What**: section 14's `gmail::` tests (drafts replaced and threaded,
the helper as the phone, sends to the test account's own address only,
the copy found by `rfc822msgid:`, the cut after the final dot, the
limits Gmail announces, the discard), the harness refusing any other
recipient; the catalogue's open questions 4, 5 and 14 answered in
spike 7's report; `CLAUDE.md` gains the drafts' and the outbox's path
and the SMTP guard; the acceptance steps in French
(`docs/acceptance/sprint-7.md`, section 15, with the phone's steps by
hand); the sprint's cleanup pass over its diff.
**Done when**: `OWL_TEST_GMAIL=… cargo nextest run --run-ignored only
gmail::` passes on the test account, `status --wire` counting no
`EXPUNGE` nor `CLOSE` and no SMTP refusal; the acceptance file lists
the maintainer's steps on the test account, then one real account.
**Size**: M
