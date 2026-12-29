# Sprint 15: what a Gmail user misses

Status: **proposed** (2026-12-29), not approved: nothing here is coded
before the maintainer answers its "Choice:" lines and approves it, and
the mockup's "Au Sprint 15" view (section 7) is approved for everything
visible. Tickets: #265 (section 1), #266 (section 2), #267 (section 3),
#268 (section 4), #269 (section 5), #270 (section 6), milestone "Sprint
15 — What a Gmail user misses". It extends
[window-reading](window-reading.md) (sections 5, 6, 12, 14, 17),
[writing](writing.md) (sections 2, 6, 10, 17),
[richer-writing](richer-writing.md) (section 4.2),
[search-mcp](search-mcp.md) (section 2, amended in place by section 2
here), [triage](triage.md) and [spam](spam.md) for the toasts and
gestures. Safety: [needs](../needs.md) section 6. Licences: decision
[0003](../decisions/0003-html-rendering.md) and `deny.toml`. Pitfalls:
CONT-06, CONT-07, CONT-12, CONT-13, CONT-21, CONT-28, CONT-34.

Facts are marked **[V]** when checked for this spec (in our code, on
the system, or at the source named), **[?]** when they must be measured
in the ticket before its code (most on the Gmail test account).

## In one page

| Ticket | What the user gets | Writes to a server or the network |
|---|---|---|
| #265 | "Se désabonner" on a fold and in the reader, by the safest way the mail offers | yes: a request to the sender, or a mail, after the user's gesture, journalled, held 10 s |
| #266 | `OR`, `AND`, `{}` and parentheses in the search, as Gmail reads them, window and MCP alike | no |
| #267 | Ctrl+F in the reader: a field, every hit marked, next and previous, the count | no |
| #268 | "Imprimer" a conversation or one mail, through the desktop's print dialog | no (the desktop's portal) |
| #269 | Misspelt words underlined in the composer, suggestions on a right click or Shift+F10, fr and en | no |
| #270 | An invitation's facts above its mail, and its answer as the maintainer chooses | depends on the choice |

**Safety framing**: no ticket gives agents anything. Unsubscribing and
answering an invitation are outward gestures: the user's own only (no
MCP tool, no gesture kind an agent's record can hold, as the Trash and
Spam), each a journal record written before anything leaves, held 10
seconds with "Annuler" and `z` (writing.md section 6: the outbox's
`held`), and said in the toast. Neither is undoable once it has left:
the toast says so in plain words after the delay. Search, find, print
and spell-check read only.

Order: #266 has no screen change worth a mockup and can start once
approved; #265, #267, #268, #269 and #270 wait for the mockup. #265 and
#270 may share the outbox's new record kinds; #267 and #268 both touch
the reader process's protocol: not in parallel.

## 1. Unsubscribe from a fold (#265)

### 1.1 The facts that decide it

- **Gmail** [V, support.google.com/mail/answer/15433283 and
  /answer/15621070]: "Unsubscribe" next to the sender's name in an open
  mail, only when the mail has `List-Unsubscribe`; a pop-up offers
  "Unsubscribe" or "Go to website" depending on the sender; Gmail "can
  send an unsubscribe request to the sender on your behalf"; "Manage
  subscriptions" lists senders with their recent count and the same
  button; after it, Gmail files that sender's new mail in Spam. It may
  take the sender a few days.
- **RFC 8058** [V, rfc-editor.org/rfc/rfc8058]: one-click is a POST to
  the `https` URI of `List-Unsubscribe` with the body
  `List-Unsubscribe=One-Click` (multipart/form-data SHOULD,
  urlencoded MAY), no cookies, no HTTP authorisation, no context; the
  sender MUST NOT redirect; the message MUST carry a valid DKIM
  signature covering both `List-Unsubscribe` and
  `List-Unsubscribe-Post`, else the receiver "SHOULD NOT offer a
  one-click unsubscribe"; and "MUST NOT perform a POST on the HTTPS URI
  without user consent".
- **Gmail's senders** [?]: since February 2024 Google asks bulk senders for
  RFC 8058 one-click, so most newsletters a Gmail account gets carry it
  (Google's sender guidelines; not re-read for this spec).
- **What we read today** [V]: `owl-mime` keeps
  `Automation.list_unsubscribe` as a **bool** only
  (`crates/owl-mime/src/lib.rs:98,248`); `owl-facts` uses it to call a
  mail automated (`crates/owl-facts/src/automated.rs:30`). The URIs are
  not kept. `List-Unsubscribe-Post` is neither read nor in
  `owl-sync`'s `HEADER_FIELDS` (`crates/owl-sync/src/message.rs:17`),
  nor is `DKIM-Signature`. A whole message's bytes are kept as a blob
  (copy.md section 2), so a rescan can read them; a header-only message
  (Spam, a copy still catching up) cannot until completed.
  `owl-facts::Auth` keeps Gmail's own `Authentication-Results` verdict,
  `dkim` included (`crates/owl-facts/src/auth.rs:13`).
- **Who can make an HTTPS request** [V]: the window's remote images
  worker, a hand-written HTTP/1.1 GET over tokio-rustls with the
  system's certificates, no cookie, no Referer, never an address of this
  computer or its network, 15 s and 10 MB at most
  (`crates/owl-window/src/reader/web.rs`). The background process has
  no HTTP code.

### 1.2 What the user sees and does

- **On a fold** (window-reading.md section 5), when its newest mail
  offers a way: "Se désabonner" at the end of the fold's line (on hover
  and on the focused row; always shown in the opened fold's head). On a
  plain row of automated mail, the same at the row's end.
- **In the reader**, for a mail that offers a way: "Se désabonner" next
  to the sender's name in the message's head, as Gmail places it (the
  mockup decides its exact look; window-drawn, outside the mail,
  CONT-12).
- **Not offered** (absent, not greyed): in Spam (it confirms the
  address to a spammer), on a
  mail whose authentication failed or that has a deceptive link
  (window-reading.md section 6's facts), on mail the user sent, on a
  header-only copy, and when the account is read-only.
- **The way** is the safest the mail offers, in Gmail's order:
  1. **one-click** (RFC 8058): an `https` URI, `List-Unsubscribe-Post:
     List-Unsubscribe=One-Click`, Gmail's `Authentication-Results` at
     the top saying `dkim=pass`, and a `DKIM-Signature` of that domain
     whose `h=` lists both headers; on a plain server, the last two
     replaced by nothing we can trust: **no one-click there**;
  2. **by mail**: a `mailto:` URI (RFC 6068: its `subject` and `body`
     taken, every other field dropped), sent from the address the mail
     was delivered to (an alias when it matches, richer-writing.md
     section 3), through the outbox: a real send, in Envoyés, the
     user's gesture (needs §6.4);
  3. **on the sender's page**: an `https` URI only: opened in the
     browser (OpenURI, as links are), nothing sent by us.
- **The gesture**: one click (or the fold's key, the mockup decides).
  Choice 1.2 below says whether a sheet asks first. Then a toast, 10
  seconds, "Annuler" and `z`:
  - one-click: "Désabonnement de <titre> dans 10 s" then "Désabonné de
    <titre> : il faut parfois quelques jours à l'expéditeur";
  - by mail: "Mail de désabonnement à <adresse> dans 10 s" then the
    outbox's own "Envoyé à 8:53";
  - on the page: no delay (nothing leaves from us): "Page de
    désabonnement ouverte dans le navigateur".
  A failure says so with the server's status in words ("L'expéditeur a
  refusé (erreur 410)"; "Pas de réseau : réessaie plus tard"); never
  retried by itself.
- **After**: Choice 1.3.

### 1.3 What the code reads and writes

- `owl-mime` keeps `List-Unsubscribe`'s URIs (each `<…>`, in order,
  `mailto:` and `https:` only; `http:` dropped: RFC 8058 needs https and
  a page over http leaks the token) and whether `List-Unsubscribe-Post`
  says exactly `List-Unsubscribe=One-Click`, and each `DKIM-Signature`'s
  `d=` and `h=`.
- `owl-facts` turns them into one fact, an enum: `None`, `OneClick
  {uri}`, `Mail {to, subject, body}`, `Page {uri}`, with the rules
  above as data and near misses as fixtures; the facts version goes
  up and older rows are rescanned (window-reading.md section 14's way).
- **Migration 0023** (only adds): `messages.unsubscribe` (the enum, as
  JSON), and, if Choice 1.3 keeps it, `unsubscribed(account, source,
  at, way)`. `HEADER_FIELDS` gains `List-Unsubscribe-Post` and
  `DKIM-Signature` (a few hundred bytes a message; CONT-30's budget
  unchanged in kind).
- **The link**: `unsubscribe {account, message}` from a `window`
  connection only (the daemon refuses it elsewhere, `not_allowed`); the
  daemon reads the fact again from the store, never a URI the window
  sends.
- **Journal**: a new record kind `Unsubscribe {message, way}` with
  states `held → sending → done | refused | failed | cancelled`, written
  before anything leaves; `held` is the outbox's 10 s. By mail, the
  record is an outbox record (writing.md section 6), built by
  `owl-compose`, no gesture kind sends (unchanged). One-click: Choice
  1.1 says who POSTs. Logs name the record and the status, never the URI
  (it holds a token naming the user).

### 1.4 Safety

- The user's gesture only: no MCP tool; an agent's record cannot hold
  `Unsubscribe` (by the types, as `send`); an agent may still *see* the
  fact (it is in the headers it can already read).
- The POST: once, no redirect followed (RFC 8058), no cookie, no
  Referer, no body but the one RFC 8058 names, never a local or private
  address (web.rs's guard), 15 s.
- Never automatic, never repeated by a rule, never for every fold at
  once (no "Tout désabonner").

### 1.5 Tests

- `owl-mime`/`owl-facts`: fixtures for each way and each near miss
  (`http:` only; Post header with another value; DKIM `h=` missing one
  header; `dkim=fail`; Spam; two URIs, mailto first then https; RFC
  2047-encoded and folded headers; garbage between brackets).
- The bench (Dovecot and its Gmail layer): a one-click POST to a local
  test HTTPS server with our test CA (rcgen), its body and headers
  checked, no redirect followed; "Annuler" inside 10 s sends nothing;
  by mail, the outbox's message on the bench's SMTP, in Envoyés; the
  daemon refuses `unsubscribe` from an MCP connection.
- The window: the button on a fold, on a row and in the reader, absent
  in Spam and on a failed authentication; the toast's words.

### 1.6 Choices

**Choice 1.1 — who sends the one-click request:**
(a) the background process, after the 10 s, from the journal record,
with web.rs's client moved to `owl-net` and given a POST (one HTTP
client, the journal holds what was asked and answered);
(b) the window's worker, the daemon only journalling (no HTTP in the
daemon, but the record and the request in two processes);
(c) never POST: a one-click mail is opened on its page like way 3.
**Recommended: (a)**: the journal rule (written before it is sent, the
answer kept) holds in one process; the code exists and only moves.

**Choice 1.2 — ask first?**
(a) no sheet: the toast with "Annuler" for 10 s, as Corbeille and Spam;
(b) a sheet only for the mail way, naming the address the mail goes to;
(c) a sheet every time, naming the way.
**Recommended: (a)**: the same pattern as every gesture; the toast
already says the way and the address, and the delay is the undo.

**Choice 1.3 — after unsubscribing:**
(a) nothing more;
(b) remember the source and the day, and if its mail keeps coming,
say it on the fold: "Désabonné le 3 janv., 4 mails depuis" (a fact,
no guess);
(c) (b), and also "Ranger" the fold's mails at once (undoable).
**Recommended: (b)**: a real fact the user cannot get otherwise; Gmail
files the sender's later mail in Spam, which we will not do by
ourselves.

## 2. Search: OR, AND, braces and parentheses (#266)

### 2.1 The facts that decide it

- **Gmail** [V, support.google.com/mail/answer/7190]: "`OR` or `{ }`:
  Find emails that match one or more of your search criteria", examples
  `from:amy OR from:david` and `{from:amy from:david}`; "`AND`: …match
  all", `from:amy AND to:david`; "`( )`: Group multiple search terms
  together", `subject:(dinner movie)`; `-` excludes. Google's Vault help
  groups values of one operator as `to:(username1 OR username2)`.
- **Case** [?]: `OR` and `AND` are said to work only in capitals,
  `or` being a word (a Gmail users' forum thread, its title seen, not
  read); measured with the precedence below.
- **Precedence of `OR` against the space** [?]: no Google page states
  it; a third-party parser lists "implicit AND, explicit AND, OR"
  without saying in which direction. **Measured first** on the test
  account with `X-GM-RAW` (the bench's Gmail layer sends it already):
  `a b OR c` against `a (b OR c)` and `(a b) OR c` on invented mails
  that tell them apart; and whether `in:trash` in one branch brings the
  Trash into the others. The grammar below is written for "OR binds
  tighter than the space" and changes with the measure.
- **Today** [V]: `owl-query` refuses `OR`, any `(`/`)` and `{`/`}`
  (`crates/owl-query/src/parse.rs:285`), in the catalogue's words
  "OR n'est pas encore pris en charge…" (`owl-words/words/fr.toml`,
  `[query] or`, `parentheses`). `Query` is a flat list of parts, all
  ANDed (`crates/owl-query/src/lib.rs:25`); `owl-store` builds FTS5
  candidate sets INTERSECTed and SQL conditions ANDed
  (`crates/owl-store/src/query.rs:395`); the window draws one chip a
  part (`crates/owl-window/src/search/chips.rs`).

### 2.2 The grammar

As amended in [search-mcp.md section 2](search-mcp.md#2-the-query-language):

```
query  := and ( AND? and )*            -- the space and AND: both must match
and    := unit ( OR unit )*            -- OR binds tighter [? measured]
unit   := '-'? ( part | '(' query ')' | '{' unit+ '}' )
part   := word | "phrase" | prefix* | op:value | op:'(' query ')' | op:'{' unit+ '}'
```

- `{a b c}` is `(a OR b OR c)`.
- `op:(a b)` applies the operator to each part inside: `subject:(dinner
  movie)` is `subject:dinner subject:movie`; `from:{amy david}` and
  `from:(amy OR david)` are `from:amy OR from:david`. Inside, only words,
  phrases and prefixes; an operator inside one (`from:(to:x)`) is
  refused.
- `-` before a group negates it: `-(a b)` is "not both", `-{a b}`
  "neither".
- Every conjunction still matches **one message**; messages are then
  grouped into conversations (unchanged).
- The Trash and Spam stay out unless the query asks for them anywhere,
  not negated (unchanged rule; per branch if the measure says Gmail
  does so).
- Limits: 1,000 characters, 32 parts counted as leaves, groups nested 8
  deep at most.
- Refused, in plain words, the span underlined: an unclosed `(` or `{`
  ("Une parenthèse n'est pas fermée"), a closing one without its
  opening, `OR` or `AND` at an end or doubled ("OR attend un mot de
  chaque côté"), an empty group, nesting deeper than 8. Inside quotes,
  `(`, `)`, `{`, `}`, `OR` are plain text (a phrase). A word holding a
  parenthesis (`foo(bar`) is refused, never guessed.

### 2.3 What the code reads and writes

- `owl-query`: `Query` becomes a tree (`Node::{All, Any, Not, Part}`),
  each `Part` keeping its span, operator, value and term as today;
  `Query::parts()` walks the leaves for the chips, `Find` and the
  attachments' excerpts. Every user of `owl_query` follows (store's
  query, inbox, lists, notify, reading; daemon's search and attachments;
  window's search and chips).
- `owl-store`: the tree becomes SQL: an `All`'s FTS5 parts stay
  INTERSECTed candidate sets; an `Any` is a UNION of its branches' sets
  when every branch is FTS5, else a boolean condition with `m.id IN
  (fts)`; `Not` is `NOT (…)`. Every typed value is still bound, never
  FTS5 syntax.
- The window: chips stay one a leaf; between two ORed leaves the word
  "ou"; a group's chips between thin brackets; ✕ removes the leaf and
  any `OR` it leaves dangling. No mockup unless the maintainer asks for
  one (the chips' look is the existing one).
- MCP: the same parser; the `search` tool's description gains the new
  forms, its limits unchanged.
- The catalogue: `or` and `parentheses` go; the new errors come in
  French and English.

### 2.4 Safety

Read-only; agents get the same language with their own audience
(search-mcp.md section 6): a group cannot widen what an agent may see,
since set apart applies after the tree (as today, after the parts).

### 2.5 Tests

- `owl-query`: the grammar's every form and refusal, spans for the
  chips, quotes around operators, `or` as a word, 32 leaves and 8 levels.
- `owl-store`: the same invented mails as the `X-GM-RAW` measure give
  the same conversations as Gmail did (the measure's results kept as the
  test's expectations, with the date measured); a group with `in:trash`;
  a negated group; the search budget test (search-mcp.md section 11)
  gains two OR queries.
- The window: chips and "ou"; ✕ on a leaf inside a group.
- MCP: an OR query through the tool.

### 2.6 Choices

**Choice 2.1 — a mix of space and OR without parentheses
(`a b OR c`):**
(a) read it as the measure says Gmail does, silently, the chips showing
the grouping;
(b) refuse it in plain words, asking for parentheses ("Ajoute des
parenthèses : (a b) OR c ou a (b OR c)").
**Recommended: (a)**: the ticket says "as Gmail reads them", and the
chips make the reading visible.

## 3. Find in the open mail (#267)

### 3.1 The facts that decide it

- **Gmail** has no find of its own: Ctrl+F is the browser's, which
  finds only what the page shows: in a folded message, its one-line
  snippet [?: from use, not documented].
- **Our reader** [V]: every body is drawn by the reader process (Blitz,
  `crates/owl-reader`), with text selection
  (`engine/select.rs`); a search's words already travel to it as
  `protocol::Find {whole, prefixes}` and unfold quoted history that holds
  them (`engine/fold.rs:508`), and the window marks a search's words in
  an attachment's excerpt (`crates/owl-window/src/reader/found.rs`).
  Nothing paints a mark inside a body today.
- Hidden text (CONT-10, the "hidden text" fact) is in the DOM but not
  shown: it must not count as a hit.
- **Keys** [V, window-reading.md section 12]: Ctrl+F, F3 and Ctrl+G are
  free; `/` is the search, and stays.

### 3.2 What the user sees and does

- **Ctrl+F** in the reader opens a field at the top of the reader
  (under its toolbar): "Chercher dans cette conversation", the count
  "3 sur 12", ↑ and ↓, ✕. Typing finds at once (no Enter: this is not
  the copy's search, decision 0004 is about the index); Enter, F3 or
  Ctrl+G the next, Shift with them the previous, wrapping around;
  Escape closes and clears the marks.
- **Matching**: a substring, case and accents folded as the index folds
  (`owl_store::fold`: `ecole` finds "École"), across inline elements
  (`fac<b>ture</b>`), not across blocks; whitespace runs equal one space.
- **Where**: Choice 3.1. Every message of the conversation is searched,
  folded ones too: a folded message or quoted history holding a hit
  **opens**, and folds back when the field closes if the user did not
  open it themselves. A message not yet copied (header only) is skipped
  and the count says "(1 mail pas encore copié)".
- **Marks**: every hit in the theme's find colour, the current one
  stronger, scrolled into view (centred if it was off screen). "Texte
  brut" (`t`) keeps the field and finds again in the plain text.
- **No hit**: "Aucun résultat", the field's border in the error colour,
  nothing moves.
- Accessibility: the count is announced (a live region) at each change;
  the current hit is the accessible selection.

### 3.3 What the code reads and writes

- Reader protocol: `FindIn {generation, text}` to each message's
  document; the reader answers `Found {generation, count, current
  rect}` per document and paints the marks as it paints a selection
  (behind the glyphs); `FindStep` moves the current hit. Hidden nodes
  (computed `display: none`, `visibility: hidden`, zero size, the
  hidden-text rules) are skipped.
- The window adds the counts, keeps which document holds the current
  hit, scrolls its column, and opens folded messages (asking their
  body as a click does).
- Writes nothing; no link request beyond a folded message's body.

### 3.4 Safety

Local and read-only: no journal, nothing for agents, no network.

### 3.5 Tests

- Reader engine: hits across inline elements, accents and case, none in
  hidden text, none across blocks, the marks' rects on the glyphs (a
  pixel test as the selection's).
- The window (iced simulator): Ctrl+F, typing, the count, Enter and
  Shift+Enter wrapping, a folded message opening and folding back,
  Escape, `t` keeping the field.

### 3.6 Choices

**Choice 3.1 — what the find covers:**
(a) the bodies only (each message's text, its quoted history);
(b) the bodies, and the window-drawn heads (sender, recipients, date)
and the subject.
**Recommended: (a)**: the bodies are where long text is; names are found
by the eye in the heads, and (b) means a second marking path in iced
widgets for little.

## 4. Print (#268)

### 4.1 The facts that decide it

- **Gmail** [?: from use, not re-read]: "Print all" on a conversation
  and "Print" in a message's menu open a printer-friendly page (the account's address, the subject,
  each message's From, To, date and body, images as shown) and the
  browser's print dialog.
- **The print portal** [V,
  flatpak.github.io/xdg-desktop-portal, `org.freedesktop.portal.Print`
  version 4]: `PreparePrint(parent_window, title, settings,
  page_setup, options)` shows the dialog and answers the settings, the
  page setup (paper, margins) and a `token`; `Print(parent_window,
  title, fd, options)` with `token` prints without asking again; option
  `supported_output_file_formats` (v3) names what we can make for "print
  to file". GNOME's backend hands the fd to `GtkPrintJob`
  (`gtk_print_job_set_source_fd`, xdg-desktop-portal-gnome `print.c`):
  in practice a **PDF** [V, source read].
- **Reachable from the window** [V]: the window already calls the
  portal over the session bus with zbus (`OpenURI`, `FileChooser`,
  `Request`, `crates/owl-window/src/desktop.rs:385-445`); `Print` is one
  more proxy of the same kind. Tests run without a session bus: a fake,
  as the file chooser's tests do.
- **Blitz cannot make a PDF** [V, DioxusLabs/blitz and
  DioxusLabs/anyrender sources]: no PDF backend among anyrender's
  crates (vello, vello_cpu, vello_gpu, skia, tiny_skia, svg, serialize);
  `blitz-paint`'s `PaintScene` is a trait "in some cases [transformed] to
  a vector format (e.g. SVG/PDF)", by whoever implements it. Blitz lays
  a document out as one continuous column: no paged media (`@page`,
  `break-inside`) beyond multicolumn.
- **A PDF writer**: `krilla` 0.8.2 (MIT OR Apache-2.0, the PDF writer
  behind Typst), its own dependencies MIT/Apache (`pdf-writer`,
  `subsetter`, `skrifa`, `flate2`…) [V, crates.io]; it draws glyphs by
  id from a font's bytes, which is what Blitz's paint commands carry.
  `flate2` is already in our tree.
- **Remote images as shown** [V]: allowed images are fetched by the
  window and handed to the reader, which decodes them
  (`reader/images.rs`, `reader/web.rs`): the print uses exactly the
  reader's documents, so what is blocked stays a placeholder.

### 4.2 What the user sees and does

- "Imprimer" (Ctrl+P) in the reader's toolbar prints the conversation:
  Choice 4.2 says which of its messages. "Imprimer ce mail" in a
  message's head prints that one.
- The desktop's dialog (printer, pages, copies, paper, "Imprimer dans un
  fichier"), then the pages: at the top the account's address, the
  subject and the count; for each message its head (from, to, cc, date,
  attachments' names) in our type, then its body as the reader drew it,
  in the **light** theme whatever the window's, images as shown.
- A toast while it is made ("Préparation de l'impression…", then
  nothing: the desktop shows its own job); a failure in plain words
  ("L'impression n'a pas pu être préparée : <raison>").
- Without a portal: "Imprimer" is absent (no fallback dialog of ours).

### 4.3 What the code reads and writes

- The window asks `PreparePrint` first (the paper's width and margins
  decide the layout), then asks the reader process for a print document:
  a generated HTML page holding our heads and each body (cleaned as for
  reading, light theme, the images the window had), laid out at the
  printable width.
- **Pages**: cut at a gap between line boxes, never through a line of
  text or an image smaller than a page (Blitz gives the boxes); a taller
  image or table is cut where it must.
- The PDF is made by Choice 4.1's way inside the reader process (no
  file, no network, as today), its bytes back over the pipe (one
  conversation: a few MB at most; a limit of 64 MB, else the error), the
  window writes them to a sealed memfd and passes the fd to `Print` with
  the token.
- Writes nothing to the store; no journal.

### 4.4 Safety

Read-only; no agent path. Printing fetches nothing: the document is the
reader's, under its namespaces; remote images are only those already
shown (needs §6.6).

### 4.5 Tests

- Reader: a conversation of two mails at A4, the page count, no line
  cut (a line's box never crosses a page edge), the light theme in a
  dark window, a blocked image as its placeholder, an allowed one drawn.
- The PDF: opened by `pdf-extract` (already a dependency) in the test,
  its pages and (if vector) its text checked.
- The window: Ctrl+P against a fake portal: `PreparePrint`, then
  `Print` with the token and a readable fd; cancelled dialog: nothing
  printed, no toast left.
- Once by hand on the maintainer's GNOME, printing to a file.

### 4.6 Choices

**Choice 4.1 — how the pages are made:**
(a) **raster**: each page drawn by `anyrender_vello_cpu` (already ours)
at 300 dpi and wrapped in a PDF of images (krilla or a small writer of
ours): least code, but the PDF holds no text (a "print to file" of an
invoice cannot be searched or copied), larger files;
(b) **vector**: a `PaintScene` of ours writing PDF through `krilla`:
text as text, small files, sharp at any size; more work (fonts,
gradients, clips mapped), one new permissive crate;
(c) **the browser**: our print page written as a self-contained HTML
file (images inlined, a `Content-Security-Policy` meta allowing nothing
remote) opened through OpenURI, printed by the browser: real
pagination for free, but the user leaves the window, and the browser
adds its own headers and footers.
**Recommended: (b)**: a printed or saved mail stays text, the reader
stays the one renderer, nothing leaves the window; it is the costlier
way (an L more than an M).

**Choice 4.2 — what "Imprimer" prints of a conversation:**
(a) every message, folded ones too, as Gmail's "Print all";
(b) the messages open in the reader only.
**Recommended: (a)**: as Gmail; "Imprimer ce mail" covers the single
one.

## 5. Spell-check in the composer (#269)

### 5.1 The facts that decide it

- **Gmail** [?: from use] leaves spelling to the browser's checker (underlines as
  typed) and adds its own server-side "Spelling and grammar"
  suggestions; we use no network (needs §3), so only the first kind.
- **Dictionaries** [V, this machine, Debian]: `hunspell-fr` 7.7
  (`/usr/share/hunspell/fr.dic`, 84,782 stems, 1.2 MB; `fr.aff` 196 KB,
  `SET UTF-8`, `FLAG long`, no compounding; MPL-2.0, Dicollecte's
  "classique") and `hunspell-en-us` 2020.12.07 (`en_US.dic` 841 KB,
  SCOWL's permissive licence; `en_US.aff` has four `COMPOUND` lines, for
  ordinals). We read them **as installed** and ship none: their licences
  bind the package's `Recommends`, not our code. Ubuntu ships the same
  packages.
- **Rust checkers** [V, crates.io and their READMEs]:
  - `spellbook` 0.4.2, **MPL-2.0**, Helix's, pure Rust, "essentially a
    Rust rewrite of Nuspell", check and suggest, "alpha", no phonetic
    suggestions, "almost all of the Hunspell test corpus tested by
    Nuspell is passing"; about 950,000 recent downloads;
  - `zspell` 0.5.5, Apache-2.0, pure Rust, check stable, "the suggestion
    API is not yet finalized", no compounding, last release 2024-06;
  - `hunspell-rs` 0.4.0 (Apache-2.0) over `hunspell-sys` 0.3.1 (MIT OR
    Apache-2.0): bindings to the C library, itself MPL-1.1/GPL-2+/
    LGPL-2.1+; FFI (`unsafe`), libhunspell at run time, last release
    2022;
  - `symspell` (MIT): edit distance on a word list, no affixes: French
    would need its forms expanded (millions); not a candidate.
  Decision 0003 allows MPL-2.0 for crates named in `deny.toml`, used
  unmodified: `spellbook` qualifies by being named there.
- **The editor** [V]: iced 0.14's `text_editor` with our highlighter;
  underlines are drawn by a canvas over the editor from a second
  cosmic-text layout of the same text (richer-writing.md section 4.2);
  since #188 the editor draws only the lines on screen (commit
  `a62737b`, tiny-skia keystroke p50/p99 7.8/13.5 ms at 2,000 lines;
  the composer's budget test types at line 1990). iced 0.14's editor has
  no context menu and no glyph positions of its own: the second layout
  gives both.
- **Unmeasured** [?], in the ticket's first half-day: a dictionary's
  load time and memory (fr and en), the time to check a word and to
  suggest for one, with the chosen crate, release build, CPUs 0-3.

### 5.2 What the user sees and does

- A misspelt word gets a **red wavy underline** under its glyphs, drawn
  by the underline canvas (above the text's own underline if both).
- **Suggestions**: a right click on the word, or Shift+F10 / the Menu
  key with the cursor in it, opens a small menu: up to five
  suggestions (Enter or a click replaces the word, one undo step),
  then Choice 5.3's entries. Escape closes.
- **Not checked**: quoted lines (`> ` and the reply's history),
  the signature, addresses, links, words with digits or `@`, a word of
  one letter, a word being typed (checked when the cursor leaves it or
  after 400 ms idle).
- **Off and on**: on by default; a switch "Vérifier l'orthographe" in
  the composer's menu, kept per account by the daemon. When a dictionary
  is not installed, that language is silently not checked, and the
  account settings say "Dictionnaire français absent". The package
  gains `Recommends: hunspell-fr, hunspell-en-us` (`packaging/deb/
  build.sh`'s list), so a normal install has both.
- The language: Choice 5.2.

### 5.3 What the code reads and writes

- The window loads the dictionaries lazily on the first composer, off
  the event loop (`spawn_blocking`), once per process; reads
  `/usr/share/hunspell/{fr_FR,fr,en_US}.{aff,dic}` (and the same names
  under `XDG_DATA_DIRS`'s `hunspell/`), nothing else, no network.
- **Cost a keystroke unchanged**: an edit marks its lines dirty; after
  400 ms idle, the dirty lines' words are checked on a blocking task
  with a generation number, and the results apply only if the text has
  not changed since; the underline canvas draws only the lines on
  screen (#188's rule). Opening a long draft checks it in chunks of 200
  lines, visible lines first. The composer's budget test types with 500
  misspelt words underlined: p50/p99 within noise of today's on
  tiny-skia and wgpu.
- The suggestions' menu uses the second layout's hit test to find the
  word under the pointer or the cursor.
- The draft's bytes never hold a mark: spelling is the window's, not the
  message's.
- Writes: the switch, and Choice 5.3's words if kept, through the daemon
  (one writer of the configuration), `[account] spell = true` and a
  global `[spelling] words = []`.

### 5.4 Safety

Local: no network, no journal; agents' drafts (writing.md section 7)
are not checked (no window); MCP gets nothing.

### 5.5 Tests

- The checker: fr and en words, accents and apostrophes (`l'école`,
  `aujourd'hui`), capitals at a sentence's start, quoted lines and
  signature skipped, a word with digits skipped, against a small
  dictionary of ours (invented `.aff`/`.dic` in `tests/fixtures`, with
  `SOURCE`), and once against the system's when installed (a test fails,
  never skips, if the package the CI installs is missing).
- The window: the underline under the right glyphs across a wrapped
  line and after an edit; a right click's menu, a replacement undone by
  Ctrl+Z; the budget test above.

### 5.6 Choices

**Choice 5.1 — the checker:**
(a) `spellbook` (MPL-2.0, named in `deny.toml` per decision 0003,
unmodified): pure Rust, check and suggest, maintained;
(b) `zspell` (Apache-2.0): permissive, but its suggestions are not
finished and it has not moved since 2024;
(c) the system's libhunspell through `hunspell-sys` (LGPL-2.1 taken
from its tri-licence, a decision too): the reference checker, but FFI,
`unsafe`, a C library at run time.
**Recommended: (a)**: the only pure-Rust one with suggestions; MPL is
already accepted for unmodified crates.

**Choice 5.2 — which language checks a word:**
(a) a word is right if **either** dictionary accepts it; the
suggestions come from the paragraph's language, guessed by which
dictionary accepts more of its words;
(b) each paragraph's language guessed the same way, and its words
checked in that language only;
(c) one language a message, from the reply's or the account's, changed
in the composer.
**Recommended: (a)**: nothing to choose or guess for checking, mixed
fr/en mail (names, English terms in French text) stays quiet; the guess
only orders suggestions.

**Choice 5.3 — the user's own words:**
(a) "Ajouter au dictionnaire" in the menu (one list for all accounts,
kept by the daemon, removable in the settings);
(b) suggestions only.
**Recommended: (a)**: without it, names and client words stay
underlined forever, and the underline stops meaning anything.

## 6. Calendar invitations (#270)

### 6.1 The facts that decide it

- **CONT-28** [V, docs/pitfalls-content.md]: Outlook and Teams put
  `text/calendar; method=REQUEST` as an alternative without a charset
  (read as UTF-8); Google adds an `application/ics` attachment too;
  `method` is sometimes missing (then the ICS's `METHOD`); `PUBLISH` is
  not an invitation; updates and cancellations match by `UID` and
  `SEQUENCE`; the `.ics` attachment is deduplicated against the inline
  part by UID; REQUEST, CANCEL and REPLY shown distinctly, buttons only
  for REQUEST and CANCEL from the organiser.
- **Today** [V]: nothing parses `text/calendar`. `owl-mime` follows
  mail-parser's RFC 8621 classification, which treats a calendar part
  without disposition as an **attachment** (fixture
  `mail-parser/regressions/mixed-calendar.eml`); its name is `None`
  unless the part names itself (`parts.rs:89`), so the window shows it
  as an unnamed file, and Google's `invite.ics` as a second one.
- **Gmail**: an invitation shows a card at the top of the mail (title,
  when, where, guests) with "Yes", "No", "Maybe" and "More options";
  "at the top of the email, select a response: Yes, No, Maybe", the
  answer going to Google Calendar [V, support.google.com/calendar/answer/
  37135]. For invitations from other calendars, users report on a
  third-party forum that Gmail's buttons add the event to their Google
  Calendar without always sending a reply to the organiser [?: not
  Google's word].
- **iTIP REPLY** [V, RFC 5546 section 3.2.3]: `METHOD:REPLY`; one
  VEVENT with `ATTENDEE` (only the replying attendee, its `PARTSTAT`),
  `DTSTAMP`, `ORGANIZER`, `UID` of the request, `SEQUENCE` if non-zero,
  `RECURRENCE-ID` only for one instance. **iMIP** (RFC 6047): sent to
  the organiser as `text/calendar; method=REPLY; charset=UTF-8`, as a
  mail.
- **Whether an iMIP REPLY we send updates the user's own Google
  Calendar** [?]: not documented; measured on the test account (an
  invitation from an invented organiser on the bench, answered by mail,
  then the test account's calendar read on the web by the maintainer or
  the test-account runbook). If it does not, the phone's calendar keeps
  showing the invitation unanswered: against needs §3 ("the phone sees
  everything").
- **Parsers** [V, crates.io]: `icalendar` 0.17.22 (MIT/Apache-2.0,
  maintained, a parser feature); `calcard` 0.3.14 (Apache-2.0 OR MIT,
  recurrence expansion, IANA time-zone resolution), its repository
  archived, development moved into Stalwart's own; `rrule` 0.14
  (MIT/Apache-2.0) for recurrences; `chrono-tz` (MIT/Apache-2.0) for
  IANA zones. Outlook names zones the Windows way with a `VTIMEZONE`
  [?: which crate reads Windows names, checked in the ticket].

### 6.2 What the user sees and does

- **A card above the mail's body**, window-drawn (CONT-12), in the
  message's head, one per distinct UID in the message:
  - its kind: "Invitation", "Mise à jour" (a REQUEST with a higher
    SEQUENCE than one already in the copy), "Annulé" (CANCEL: the title
    struck, the card grey), "Réponse : <nom> accepte / refuse / peut-être"
    (REPLY), "Événement" (PUBLISH, no answer);
  - **when**: the day and hours in local time, "mardi 6 janvier, 15:00 –
    16:00", the event's own zone added when it differs ("9:00 – 10:00 à
    New York"); all day, several days; a recurrence in words for the
    common rules (each day, each week on given days, each month, each
    year, an interval, until or a count), else "Se répète";
  - **where**: the location; a link in it (a video call) as a link with
    the usual safety (its real target, CONT-13);
  - **who**: the organiser, then "toi et 6 autres", the list on a click,
    each with their answer when the ICS gives it;
  - the user's own answer, when the ICS or a later REPLY in the copy
    says it.
- **A stale card says so**: a REQUEST whose UID has a later SEQUENCE or
  a CANCEL in the account's copy gets "Remplacée le <jour>" or "Annulé
  le <jour>" with a link to that mail.
- The unnamed calendar part and a duplicate `.ics` leave the
  attachments list (the `.ics` stays downloadable from the card's
  menu: "Enregistrer le fichier .ics").
- **The answer**: Choice 6.1.

### 6.3 What the code reads and writes

- `owl-mime` keeps each `text/calendar` part's section (and
  `application/ics` attachments'), UTF-8 when no charset.
- The ICS is untrusted input: parsed in the attachments' text worker
  (decision 0004's confined worker, `owl-extract`), never in the daemon's
  own process; the worker answers a small typed summary (method, UID,
  SEQUENCE, RECURRENCE-ID, summary, start, end, zone, all-day, RRULE as
  data, location, organiser, attendees with PARTSTAT, a size limit of
  1 MB an ICS, 500 attendees kept).
- **Migration 0023** (shared with #265; only adds): `invitations
  (message, uid, sequence, recurrence_id, method, summary JSON)`, indexed
  by `(account, uid)`, filled when a body is indexed and by a rescan of
  messages with a calendar part, newest first.
- The window reads the summary and the UID's other rows for the stale
  marks; times are formatted with the user's zone (wall-clock, for
  people: CLAUDE.md "Time").

### 6.4 Safety

- Showing is read-only.
- Answering, if it sends (Choice 6.1 (b) or (c)): the user's own
  gesture, through the outbox (held 10 s, "Annuler", `z`, in Envoyés),
  to the ORGANIZER's address only, from the address the invitation
  named as attendee (the account's or an alias); never an agent's (no
  MCP tool, no gesture kind). An invitation whose authentication failed
  gets no answer buttons ("Vérifie l'expéditeur d'abord").
- Opening a calendar page is an OpenURI, nothing sent by us.

### 6.5 Tests

- Fixtures written by us (`example.com` organisers, a `SOURCE` file):
  Outlook-like (REQUEST as the third alternative, no charset, Windows
  zone with VTIMEZONE), Google-like (inline part plus `invite.ics`, IANA
  zone), a CANCEL, an update with a higher SEQUENCE, a REPLY, a PUBLISH,
  a weekly recurrence with an exception, an all-day event, a broken ICS
  (no panic, no card, the part stays an attachment).
- Worker: each fixture's summary; the limits.
- Store: the stale marks across two messages of one UID.
- The window: each card's words, local and foreign zones.
- If an answer sends: the iMIP REPLY's exact bytes (RFC 5546's required
  properties only, the attendee's PARTSTAT), on the bench's SMTP, in
  Envoyés; refused from MCP.

### 6.6 Choices

**Choice 6.1 — the answer:**
(a) **open the calendar's page**: for a Gmail account, "Ouvrir dans
Google Agenda" at the event's day (the account chosen in the address;
the exact URL [?] checked on the test account), where Google records
the answer and tells the organiser; plain servers: facts only;
(b) **send the iTIP REPLY ourselves**: "Oui", "Peut-être", "Non" on the
card, an iMIP mail through the outbox, every account;
(c) **(a) for Gmail accounts, (b) for plain servers**;
(d) **facts only**: no answer of ours (Google's invitations carry their
own answer links in the body already).
**Recommended: (a)**: on Gmail the answer lands where the phone sees it
and no new send path is built; (b)'s reply likely leaves the user's own
Google Calendar unanswered [?], and plain servers can get (b) later
when asked.

## 7. The mockup: what its "Au Sprint 15" view adds

After the choices, one view, one scenario a ticket, in the mockup's own
components (no hand-drawn one-offs), bolder than Gmail side by side:

- **#265**: a fold with "Se désabonner" (hover and focus), the opened
  fold's head, the reader's head next to the sender; the toast's two
  steps for one-click and for mail; Choice 1.3's line on a fold if
  kept.
- **#267**: the find field under the reader's toolbar, its count and
  arrows, marks in two mails (one opened by the find), "Aucun
  résultat".
- **#268**: "Imprimer" in the toolbar and in a message's head; one
  printed page (A4) as the PDF will look: our heads, a body, a blocked
  image's placeholder.
- **#269**: a composer with two wavy underlines (one French, one
  English word) and the suggestions' menu.
- **#270**: four cards above their mails: an invitation (with Choice
  6.1's answer), an update, a cancellation, a reply; a stale card.
- **#266**: none, unless asked: the chips' "ou" uses the existing chip.

## 8. Left for later

| What | When |
|---|---|
| "Manage subscriptions": a list of every source with a way to unsubscribe | when asked |
| Filing a source's later mail in Spam after unsubscribing (Gmail's way) | not planned: hocus-owl does not move mail by itself |
| Grammar checking, autocorrect | not planned (needs §3: no AI, no network) |
| Find in the window-drawn heads (if Choice 3.1 is (a)) | when asked |
| Printing several conversations at once | when asked |
| Creating events, a calendar view, answering from MCP | not planned |

## Choices to confirm

1.1, 1.2, 1.3 (section 1.6), 2.1 (2.6), 3.1 (3.6), 4.1, 4.2 (4.6), 5.1,
5.2, 5.3 (5.6), 6.1 (6.6).
