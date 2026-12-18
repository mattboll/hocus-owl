# Sprint 10: richer writing

Status: **proposed**, for the maintainer's approval, with the mockup's
"Au Sprint 10" view (section 5); his choices of 2026-11-29 are in
"Choices, confirmed" at the end. Tickets:
[sprint-10-tickets.md](sprint-10-tickets.md). Built on
[writing](writing.md) (sections 2 and 5: the composer and the message
sent; #151's notes there: the display name and the plain
signature, as built), [opening](opening.md) section 3 (sending from a
plain server), decisions [0002](../decisions/0002-sync-protocol.md) (no
Gmail API; GOA's token answers 403 `accessNotConfigured` to it) and
[0003](../decisions/0003-html-rendering.md) (the reader, Blitz, and its
sanitizer), which it extends and does not redesign. Pitfalls CONT-01,
CONT-03, CONT-08 to CONT-10, CONT-33 to CONT-36, CONT-39, CONT-40,
SYNC-24. Needs §3 (the server is the truth; no AI), §6.

## In one page

Sprint 10 finishes writing. First what Sprint 7's MVP cut deferred, as
[writing](writing.md) already designs it (#150, #110, #113, #116; #151
done), and the touchpad's kinetic scrolling (#185, its issue). Then
three things this spec designs, so that he writes as in Gmail's page:

- **His real signature** (#102): **taken from Gmail** ("Reprendre ta
  signature de Gmail": the signature block of his newest mail that
  Gmail itself sent), or pasted HTML, or his plain text with a logo.
  Kept here, cleaned as the reader cleans a mail, shown as it will be
  received; sent **inside** the mail (`cid:`), never as a link to fetch;
  its plain-text part says it in words.
- **His other addresses** (#103): the addresses Gmail sent his mail
  from, **found in Envoyés**, at Google only (never another provider's:
  Gmail stops sending as those in January 2027); a **De** picker among
  one account's addresses (never another account's); a reply leaves
  from the address it was written to.
- **Formatting** (#104): bold, italic, underline, a text colour from a
  short palette, two kinds of list, links, quotes; a bar, and Gmail's
  keys; sent as HTML with a plain-text part that says the same; plain
  text stays a choice per mail.

**No Gmail API, no new permission.** Gmail keeps signatures and aliases
in settings that neither IMAP nor SMTP reach, and GOA's token cannot
call the API (0002). Everything here is learnt from the copy he already
holds, and confirmed by him before it is kept (the maintainer's choice
of 2026-11-25, on #151).

| Scenario | What this sprint gives it |
|---|---|
| S42 (new) | "Ta signature de Gmail": his signature with its logo, taken from a mail Gmail sent, previewed, kept; pasted HTML cleaned and what was removed said |
| S43 (new) | "Écrire depuis une autre adresse": a reply to a mail written to contact@ leaves from contact@, with its name and signature; De lists the account's addresses |
| S44 (new) | "Mettre en forme": bold, underline, a colour, a list, a link; plain text for one mail; a draft edited on the phone says what it dropped |
| S16, S17 | Drafts on Gmail, one per draft, the phone's edit taken or asked (#110, writing.md section 4) |
| S18 | Recipients suggested from the people this account wrote to (#116) |
| S19 | The forgotten-attachment check; a file dropped on the composer (#150) |
| S25 | Agents' drafts through MCP (#113, #116) |

What changes in writing.md's design: section 2's "De: not a picker"
becomes a picker among **one account's** addresses (the account itself
still never changes, CONT-01); section 5's "No aliases" ends; the
editor is no longer plain text only; #151's signature leaves the
editor's text for a block under it (choice 2).

## 1. What comes from writing.md, unchanged

| Ticket | Its spec |
|---|---|
| #151, the display name and a plain signature per account | done: writing.md sections 2 and 12 ("As built", Sprint 10) |
| #150, the attachment check, dropped files, why a recipient is there | writing.md sections 2 and 5 (as approved before the MVP cut) |
| #110, drafts on the server | writing.md section 4 |
| #113, agents' drafts through MCP | writing.md section 7 |
| #116, recipients' suggestions, agents' drafts in the window, settings | writing.md sections 2, 7 and 8; its "Nom affiché" and "Signature" were built by #151 |
| #185, kinetic scrolling | its issue (opening.md section 6.4.1 for the wheel) |

## 2. The signature with an image or HTML (#102)

### 2.1 What a signature is

A signature belongs to **an address** (choice 1): the account's own, or
one of its aliases (section 3). An alias without its own takes the
account's. Each is one of three kinds:

- **Texte**: #151's, plain, typed in the settings.
- **Texte et image**: the same text with images under it (a logo),
  added from a file. After #104, the text takes the formats of section
  4.1 too (bold, italic, underline, a colour, links), with the same bar.
- **HTML**: taken from Gmail (2.2) or pasted (2.3). Kept cleaned, shown
  in the preview; not edited here: "Remplacer…" or "Revenir au texte".

Limits, refused in words before anything is kept: the HTML at most
10,000 characters (Gmail's own limit for a signature); images PNG, JPEG
or GIF only (no SVG: it can carry script), three at most, 1 MB
together ("logo.png pèse 2,4 Mo ; 1 Mo au plus pour une signature").

**Where it is kept.** The background process writes it (the one
writer): the configuration keeps the **plain-text version** in #151's
`signature` (for an alias, in its own address entry, section 3.5); an
HTML or image signature lives in the account's folder,
`$XDG_DATA_HOME/hocus-owl/<account id>/signatures/<address>/`
(`signature.html` with `cid:` references, and its images by content
hash), written as every store file is (a temporary file, `fsync`,
`rename`). The plain-text version of an HTML signature is generated
(2.6), not typed. Removing the account's copy removes them.

### 2.2 "Reprendre ta signature de Gmail"

The maintainer's chosen way (2026-11-25, on #151). Gmail's page and app
wrap the signature they insert in `<div class="gmail_signature"
data-smartmail="gmail_signature">` in the HTML they send, and the copy
holds every sent mail.

1. In the account's writing settings, under an address, he presses
   "Reprendre ta signature de Gmail".
2. The background process looks, in the account's `\Sent`, at the 200
   newest messages **from that address** whose Message-ID ends in
   `@mail.gmail.com` (written by Gmail's page or app: ours carry
   `@<the From domain>`, writing.md section 5, so ours are never taken),
   and takes the newest one whose HTML holds such a block **outside
   any quote** (not inside `blockquote`, `div.gmail_quote` or a
   forwarded part: those are other people's signatures).
3. The block is cleaned (2.4). Its images: a `cid:` image is taken from
   that mail's own parts; a `data:` image is decoded; an `https` image
   (Gmail hosts the images of a signature it inserts, at
   `googleusercontent.com`) is **named, not fetched**: "1 image chez
   googleusercontent.com, téléchargée une fois si tu la gardes".
4. The window shows what was found: the preview (2.5), where it comes
   from ("De ton mail du 26 nov. à Gérard Lenoir, écrit sur Gmail"),
   and "Une autre" (the next older mail with a different block), then
   "La garder" or "Annuler". **Nothing is kept before "La garder".**
5. On "La garder", the window fetches the named images once, on its
   image worker, by the reader's rules (window-reading.md section 5:
   `https` only, no cookie, no Referer, 10 MB and 15 s an image), and
   hands the HTML and the bytes to the background process
   (`set_signature`), which checks the limits again and keeps them. An
   image that fails is left out and said ("Le logo n'a pas pu être
   téléchargé : délai dépassé. La signature est gardée sans lui.").
6. None found: "Aucun mail envoyé de Gmail avec une signature, parmi
   tes 200 derniers envoyés de alex@…".

If the signature changes in Gmail, he takes it again the same way
(choice 3). Gmail changes nothing: the copy is only read.

### 2.3 Pasted HTML, and an image added to a text

- **"HTML…"** opens a field to paste HTML, or "Ouvrir un fichier…" (an
  `.html` file, through the portal). It is cleaned (2.4), and **what was
  removed is said before it can be kept**, by kind and count: "Retiré :
  1 script, 1 formulaire, 2 images à distance (pixel.gif chez
  t.example, banniere.png chez cdn.example)." Remote images are offered
  as in 2.2: "Les intégrer" (fetched once, on "Garder") or left out.
- **"Image…"** adds an image file to a text signature (the portal's file
  chooser), under the text, with its name as its `alt`, which he can
  change ("Texte de l'image"): it is what the plain-text part and a
  screen reader say.

### 2.4 Cleaning

The reader's sanitizer (0003: html5ever, ammonia for the structure, our
allowlist for CSS) with the quote's rules (writing.md section 5: no
`<style>`, `position`, offsets, `z-index`, body colours, `<link>`,
resource hints), and for a signature: no `<form>`, `<script>`, event
attribute, `iframe`, `object`, `embed`, `meta`, `base` (CONT-08); links
`http`, `https` and `mailto` only (CONT-14); images `cid:` only once
embedded; tables kept (Gmail's signatures are often tables); `style`
limited to the allowlist (colour, font weight, style and size between
10 and 24 px, text decoration, margins and padding, an image's width
and height, borders, a background colour, alignment). **What is kept is
the cleaned HTML**, and the preview shows exactly what is kept, so
what he sees is what is sent. The sanitizer runs before the window
shows anything (CONT-10: no re-parse after cleaning).

### 2.5 The preview

Drawn by the reader (Blitz, its own process, no network) as a recipient
would see it: in the window's theme, and in the other one by a switch
"Clair · Sombre" (a logo whose black text is on a transparent
background disappears on a dark reader: he should see it before
sending, CONT-59). Under it, "En texte brut": the plain-text version
the plain part carries (2.6).

### 2.6 In the composer and in the message

- **In the composer** (choice 2): the signature is a **block under the
  text**, drawn as the preview, owned by De (CONT-36): changing De
  swaps it; ✕ leaves it out of this mail (Ctrl+Z, or ✕ again,
  "Remettre la signature", brings it back); reopening a draft never
  adds it again (the draft's own block is found by its class). #151's
  plain signature moves from the editor's text into this block, so
  that every kind behaves the same.
- **The HTML part**: after the text, the signature in `<div
  class="gmail_signature" data-smartmail="gmail_signature">`, Gmail's
  own markup, as the quote uses Gmail's (CONT-33), so that Gmail's page
  and app treat it as a signature; then the quote.
- **Its images**: `multipart/related` around the HTML and the images,
  inside `multipart/alternative` (then `multipart/mixed` with the
  attachments):

  ```
  multipart/mixed                      (only with attachments)
    multipart/alternative
      text/plain
      multipart/related
        text/html                      (<img src="cid:…">)
        image/png  Content-ID, Content-Disposition: inline; filename
    the attachments
  ```

  Each image gets a **new Content-ID per message** (`<random@the From
  domain>`), so that it never clashes with a forwarded mail's `cid:`
  parts (CONT-35), and `inline` with a file name (lettre #723: an
  inline part without them shows as an attachment in Apple Mail).
- **The plain part**: after `-- `, the plain-text version: the text,
  a link as "texte <https://…>" (the address alone when it is the
  text), an image as its `alt` text in brackets, nothing for an image
  without one. Wrapped by quoted-printable's soft breaks, as Sprint 7's
  text (writing.md section 5).

### 2.7 Safety

- Reading the copy only: nothing changes on Gmail; nothing is kept
  without "La garder"; nothing is fetched without it, and only the
  images it names.
- The message carries no remote reference of ours: a recipient opening
  it fetches nothing (needs §6.6).
- Logs never hold a signature (it holds names, addresses, phone
  numbers): counts and sizes only.

### 2.8 Tests

- `owl-compose`: a signature with a logo gives the structure above;
  the Content-ID is new, unique and referenced once; `inline` with its
  file name; the plain part holds `-- `, the link as `<url>`, the image
  as its `alt`.
- The import (`owl-daemon`, fixtures written by us in `example.com`):
  a Gmail-written sent mail with a `gmail_signature` block and a `cid:`
  logo (taken, logo included); one with an `https` logo (named, not
  fetched); one whose only block is inside a quote (not taken); one of
  ours with the class (not taken: its Message-ID); none (said).
- Cleaning: CONT-08's `active.eml` vectors pasted as a signature are
  removed and each counted in the words; a remote image is named; the
  limits refused in words.
- CONT-36's test: a reply from contact@, saved, reopened, De switched
  to alex@ and back, sent: exactly one signature, contact@'s, before
  `div.gmail_quote`.
- The window: `shots::` of the writing settings (the preview in both
  themes, the import, a paste with what was removed), both languages.
- The bench: sent to the bench's SMTP and opened in our reader: the
  logo shows, and the reader's namespace makes no request.

### 2.9 As built

- **The link's 1 MiB line** (decided 2026-11-29): the 1 MB image limit
  stays. "Image…" names the chosen file's path in `set_signature`
  (`images: [{src, path}]`), read by the background process as
  `draft_attach` reads one: window connections only, never MCP. What
  else does not fit in a line (pasted HTML holding its images inline, an
  image the window fetched on "La garder") goes in 512 KiB pieces by
  `signature_bytes`, as an agent's attachment does (`draft_attach_bytes`,
  #113), and `set_signature` names it (`html_staged`, `images: [{src,
  staged}]`). `find_gmail_signature`'s answer carries the found block's
  images as `data:`; a block whose images do not fit in the answer's
  line (over about 700 KB of images) is refused in words.
- **The block in the composer**: a draft's `signed` flag (store schema
  v16, `DraftFieldsLine.signed`, `false` once ✕ is pressed); its text
  never holds the signature. The message gets the From address's block
  when it is built, sent or uploaded to the server's Drafts; a version
  read back from the server finds its block by Gmail's class (outside
  quotes), sets `signed` and drops the plain part's `-- ` tail. Agents'
  drafts are signed the same way; an agent echoing the signature under
  its text has it taken out.

## 3. Gmail's send-as aliases (#103)

### 3.1 How hocus-owl learns them

Neither IMAP nor SMTP lists them; the API does (`users.settings.sendAs`)
but GOA's token cannot call it (0002). Gmail sends only from the
account's address or a verified alias: another `From:` is rewritten to
the account's address (SYNC-24, [I]: checked on the test account by
this ticket). So **the From addresses of the mails in Envoyés that
Gmail itself wrote** (Message-ID `@mail.gmail.com`) are addresses Gmail
accepted, each at the time of its mail (choice 4).

**Google's addresses only** (choice 5): on a gmail.com account,
addresses at `gmail.com` or `googlemail.com`; on a Google Workspace
account, addresses at the account's own domain, and at **another domain
of the same Workspace** (a secondary or alias domain) once Gmail itself
has sent a mail from it (#195, the maintainer's rule of 2026-11-30):
without the API, a mail Gmail wrote from it, found in Envoyés as the
other aliases are, is the only sign of those domains. A gmail.com
account has no domain of its own (any other address goes through
another provider's SMTP), and no Workspace owns Google's consumer
domains: neither takes an address there on that sign. The From check
after each send still catches an address Gmail rewrites. Any other
address is never listed, never in De, never kept: CONT-01 quotes
Google's help, "Starting January 2027, Gmail will no longer support the
"Send as" feature for third-party email addresses", and offering one
now would offer what stops in weeks.

- **Found**: the store's reader query lists the distinct From addresses
  of those mails at Google's domains above, other than the account's
  own, with how many, the newest date and the newest display name. The
  settings show them, and
  he ticks the ones the picker offers ("Proposer"); none is offered
  before he ticks it.
- **Typed**: "Ajouter une adresse…", for an alias Gmail has not sent
  from yet; one at another provider is refused as typed ("Seulement une
  adresse en @ondine.example : Gmail n'envoie plus depuis les autres
  fournisseurs à partir de janvier 2027"); on a Workspace account, one
  at another domain not found in Envoyés is refused as typed ("Seulement
  une adresse en @ondine.example, ou une adresse d'où Gmail a déjà
  envoyé un mail : elle apparaît alors dans cette liste"). Checked by a mail **he**
  sends from it to the account's own
  address ("Vérifier en t'envoyant un mail", his gesture; writing.md
  section 6's outbox, with its hold and undo): its copy in Envoyés says
  whether Gmail kept the From. Kept: offered. Rewritten: "Gmail l'a
  remplacée par alex.martin@… : ajoute-la d'abord dans les réglages de
  Gmail, « Envoyer des e-mails en tant que »." The mail stays a mail
  like any other, in Envoyés and in his inbox.
- **After every send** from an alias, writing.md section 6's check of
  the copy in Envoyés also reads its `From:`: rewritten, the alias
  stops being offered and the outbox's line says "Parti, mais de
  alex.martin@… : Gmail n'accepte plus contact@ comme adresse d'envoi."
  This is how an alias Gmail dropped is found.

### 3.2 The De picker

- **De** shows the address in use and its name; with more than one
  address offered, a picker. Its menu, "Écrire depuis", lists **this
  account's** addresses only (its own first, then the aliases by use),
  each with its name; "part seulement de Travail" stays (CONT-01: the
  account never changes in a composer).
- **The default**: a new message, the account's default address (its
  own, unless another is marked "par défaut" in the settings). A reply,
  a reply to all, a forward: the first offered address found in the
  original's `To`, then `Cc` (Gmail's dots and `+tag` on gmail.com
  addresses, case ignored: CONT-03's "me" set); none, the default. In
  the menu, that address says "reçu ici". **Never an address of the
  message that is not offered** (CONT-01: a colleague's address on the
  same domain is never a From).
- **Changing De** changes the name and swaps the signature block (2.6);
  the draft is saved with it.
- **A draft whose From is not offered** (written on the phone from an
  alias not ticked): found in the list, the composer offers to tick it
  in one line ("Ce brouillon part de factures@ : la proposer ?");
  unknown, or at another provider, De falls back to the default and
  says so in that line.
- **Reply to all** removes every alias, found or typed, offered or not,
  from the recipients (CONT-03), and the From addresses at other
  providers Gmail sent his mail from, though they are never offered.
- **Agents' drafts** (#113) follow the same default; they do not choose
  De (section 7).

### 3.3 Sending

`From:` the alias with its name; Message-ID at the alias's domain
(writing.md section 5's rule); SMTP authenticated as the account, as
always, and `MAIL FROM` the alias, as Gmail's own page sends. The
outbox, the hold, the check in Envoyés are writing.md section 6's. To
check on the test account (#152, the path to real mail): the copy lands
in Envoyés once; the phone shows the alias; an alias Gmail is set to
send "through another server" still goes (SYNC's open questions 5 and
6).

### 3.4 A plain server's addresses

A plain server (Sprint 9) lists nothing either. "Ajouter une adresse…"
there is typed only, not checked (most servers refuse a From the login
does not own, at `MAIL FROM` or after `DATA`): a refusal is the
outbox's "Refusé : <ce que dit le serveur>", and the address stays
offered until he removes it. Choice 5 is Gmail's: a plain server's
typed addresses are not limited to a domain.

### 3.5 Where they are kept

The configuration, per account: its addresses (`address`, `name`,
`signature`, `default`), written by the background process
(`set_account`'s new `addresses`). What was found (counts, dates) is
not configuration: the reader query computes it when the settings open.

### 3.6 Tests

- The store's query: Gmail-written sent mails from the account,
  contact@ and an alias last used in 2023; one of ours sent from an
  unverified address (its copy rewritten to the account's) listed as
  nothing; one Gmail wrote from an address at another provider not
  listed; counts and dates. Typed, an address at another provider is
  refused in words; on a gmail.com account, a `gmail.com` alias is
  accepted.
- The default: `To` contact@ gives contact@; `Cc` factures@ gives
  factures@; `_alex.martin+devis@gmail.com` matches
  `_alexmartin@gmail.com`; CONT-01's fixture (a colleague at the same
  domain in `To`) never gives the colleague.
- `owl-smtp` against the bench's responder: `From:` and `MAIL FROM` the
  alias; Message-ID at its domain.
- The check after a send: the bench's Gmail layer rewrites the From;
  the alias stops being offered and the words are said.
- CONT-03: a reply to all removes every alias, and an address at
  another provider Gmail sent from.
- The window: the picker's menu, keys (↑ ↓ ↵, Échap) and accessible
  names; `shots::` both themes and languages.

### 3.7 As built

- **The copy's From** is read by the look in All Mail itself (`UID
  FETCH` of the found copy's `From` header), kept on the outbox entry
  (store schema v17, `outbox.copy_from`), and carried by its `sent`
  event: Gmail's Sent is a label the catch-up may not look at for a
  while, so waiting for it to store the copy left a typed alias
  `checking`.
- **The addresses** go with `set_account`'s `addresses` (the whole
  list), kept before the rest of the change, as its servers are: a
  refusal keeps nothing. De's change is its own request, `draft_from`
  (the draft saved from that address, its signature answered), since
  the composer's block must be swapped at once.
- **De's order**: its own address, then the aliases as the background
  process keeps them, those found in Envoyés by how many mails Gmail
  sent from each when he last set the list, those typed after.
- **"reçu ici"** comes with `draft_open`'s answer (`received`), not
  kept, as `why`: a reply opened again has none.
- **The settings' list** ("Tes adresses", in "Régler <compte>", its
  part "Écrire", above "Nom affiché"): its own address, those kept, then those found and not
  kept. "Proposer" on keeps a found address with its newest name; off
  forgets it, its name and signature with it. Only an address kept can
  be picked: "Nom affiché" and the signature below are then its own
  (empty in the configuration while they are the account's, so that
  they follow it). "Vérifier en t'envoyant un mail" keeps it `checking`,
  then closes the sheet on a new message from it to the account's own.
  An address at another provider is refused in the window, before any
  request.

## 4. Rich text in the mails written (#104)

### 4.1 The formats

Eight (choice 6), with Gmail's keys, which his fingers know:

| Format | Key | In the plain part |
|---|---|---|
| Gras | Ctrl+B | the text |
| Italique | Ctrl+I | the text |
| Souligné | Ctrl+U | the text |
| Couleur du texte | none (Gmail has none) | the text |
| Liste à puces (two levels: Tab, Maj+Tab) | Ctrl+Maj+8 | `- ` |
| Liste numérotée | Ctrl+Maj+7 | `1. ` |
| Lien | Ctrl+K | `texte <https://…>` |
| Citation | Ctrl+Maj+9 | `> ` |

**The palette**: "Automatique" (no colour set: the reader's own, black
on Gmail's page, light on a dark reader) and five colours, each at
least 3.6:1 on Gmail's white page and on the reader's dark paper
(`#181D2B`) at once, about the most one colour can have on both:

| Name | Colour | On white | On `#181D2B` |
|---|---|---|---|
| Rouge | `#E0382C` | 4.4 | 3.8 |
| Orange | `#C45C00` | 4.3 | 3.9 |
| Vert | `#1E8E3E` | 4.2 | 4.0 |
| Bleu | `#2F7BEA` | 4.1 | 4.1 |
| Violet | `#A142F4` | 4.6 | 3.7 |

No black, grey or white: "Automatique" is the text's colour in every
theme, and a fixed black vanishes on a dark reader. The editor draws a
colour as it will be sent, in both themes.

Not in the list: headings, fonts and sizes, a highlight (a background
colour), a colour outside the palette, alignment, images in the text,
tables.

### 4.2 The editor

iced 0.14's `text_editor` has no rich text, but its highlighter gives
any run of a line a colour and a font (weight, style). So (choice 7)
**the editor stays iced's `text_editor`**, with its input methods,
selection, clipboard, accessible role and Sprint 7's undo
(`ui::history`), and **the formats live beside the text**:

- **Runs**: a range and a mark (bold, italic, underline, a palette
  colour, a link and its address),
  kept by the composer and moved by each edit (an insertion shifts what
  follows and takes the marks of the character before; a deletion
  shrinks or drops them). Typing inside a mark extends it; a mark
  toggled with no selection applies to what is typed next.
- **Lines**: each line's kind (paragraph, bullet item and its depth,
  numbered item, quote). A list's mark is real text at the line's start
  (`• `, `1. `), drawn in the account's colour; Enter in an item
  continues the list, Enter on an empty item ends it, Backspace at an
  item's start turns it back into a paragraph; numbers follow their
  items. A quote's line starts with `> `, drawn faint. What the editor
  shows is what the plain part says (lists' `• ` as `- `).
- **The highlighter** draws runs and lines from that model (a colour,
  and a font's weight and style); a change of formats re-highlights
  from the first changed line.
- **Underline** is not the highlighter's (iced 0.14's `Format` holds a
  colour and a font only), and `text_editor` gives no glyph positions.
  The editor grows with its text inside the composer's scrollable (no
  scrolling of its own), so a cosmic-text layout of the same text, font,
  size, line height, width and wrapping, kept beside it, places each
  underlined run and each link; a canvas laid over the editor
  (`stack!`) draws their lines, in the run's colour.
- **Undo**: `ui::history`'s entries carry the formats with the text, so
  Ctrl+Z undoes a Ctrl+B as it undoes a word.
- **A spike first**, in the ticket, half a day: 2,000 lines with 500
  runs, a keystroke within a frame (16 ms), the underline's second
  layout included; the underlines on their glyphs, to the pixel, across
  wrapped lines, accents, emoji and a resize; dead keys and compose
  unaffected; Orca reads the text. If it fails, the maintainer chooses
  again (our own editor widget on iced's rich text, two to three weeks,
  or no underline) before more code.

### 4.3 The bar

Under Objet, above the text, while "Mise en forme" is on: seven formats
as toggle buttons, **filled in the account's colour when the caret or
the selection is in that format**, each with its key on hover, and
"Couleur du texte"; on its right, "Texte brut" (this mail only). A
screen reader hears each button's name and state ("Gras, activé"), and
each change ("Gras activé").

**A colour**: "Couleur du texte" is an "A" over a bar in the colour at
the caret (the text's own for "Automatique"); it opens the palette
under it, "Automatique" first then the five, each a swatch with its
name, the one at the caret ticked (← → ↵, Échap). On a selection it
colours the selection, else what is typed next. Its accessible name
says the colour ("Couleur du texte : rouge").

**A link**: Ctrl+K or its button opens a field under the bar, "Adresse
du lien" (`https`, `http` or `mailto`; `www.…` gets `https://`), ↵
keeps it; on a selection, the selection becomes the link's text, else
the address does. The caret in a link shows its address under the bar,
with "Modifier" and "Retirer le lien". An address typed in the text
(`https://…`) becomes a link when sent, as in Sprint 7.

**"Texte brut"** turns the mail into plain text: the formats are
dropped, colours and underline with them (lists keep their `- `, quotes their `> `), Ctrl+Z restores
them; it is sent as Sprint 7's plain text with its generated HTML twin.
"Mise en forme" turns it back. **A new mail starts formatted; a reply to
a mail with no HTML part starts in plain text** (choice 8).

### 4.4 Paste

When the clipboard offers `text/html` (iced 0.14's clipboard reads
text only: a permissive crate reads the HTML flavour, arboard or
wl-clipboard-rs, chosen in the spike with `cargo deny`), it is cleaned
by the reader's sanitizer and **mapped to the list**: `b`, `strong` or
a weight of 600 and more to bold; `i`, `em` to italic; `u` or an
underline outside a link to underline; a colour (a `color` style,
`<font color>`) to the nearest of the palette by hue, and a colour with
little saturation (black, greys, white) to "Automatique", so that a
page's dark text never stays fixed for a dark reader; `ul`, `ol`, `li`
to lists; `a` with an allowed address to a link; `blockquote` to a
quote; everything else to its text, paragraphs and line breaks kept.
Ctrl+Maj+V pastes the plain text.

### 4.5 The message sent

`multipart/alternative`, as writing.md section 5, with:

- **text/html** written by us, short: a `div` per paragraph, `b`, `i`,
  `u`, `span style="color:#e0382c"` (the palette's), `ul`, `ol`, `li`,
  `a href`, `blockquote` with Gmail's quote style inline
  (`margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex`);
  no class or font set, and a colour only where he chose one, so the
  recipient's client shows its own;
  then the signature (2.6) and the quote (CONT-33, unchanged).
- **text/plain**: as the table of 4.1 says; then `-- ` and the
  signature, then the quote with `> ` (unchanged). It reads alone.
- `multipart/related` for the signature's images and a forward's
  `cid:` parts (CONT-35).

### 4.6 Drafts

- **Here**: the store's draft keeps the text, its runs and lines, and
  "Texte brut" (migration; `draft_save` takes `formats` and `plain`).
- **On the server** (#110): the same two parts as a sent mail. Opened
  again, our own HTML reads back to the same text and formats (a round
  trip, tested).
- **Edited on the phone** (Gmail's app writes its own HTML): read back
  by 4.4's mapping: its colours take the palette's nearest. What the
  list cannot hold (a highlight, a size, a font, an image in the text)
  is dropped and said once, over the text, with the colours if one
  changed: "Modifié ailleurs : le surlignage n'est pas gardé ici, les
  couleurs prennent celles de la palette." **Nothing is written to the server until he changes
  the draft**: opening it does not strip the phone's formats from
  Gmail's copy.

### 4.7 Replies and forwards

The quote is writing.md section 5's: the original's HTML cleaned, under
`div.gmail_quote`, folded under the composer, not edited. Unchanged.

### 4.8 Tests

- `owl-compose`: each format to HTML and to plain text; our HTML read
  back gives the same formats (round trip); a fixture shaped like
  Gmail's app's HTML (`<div dir="ltr">`, `<font color>`, `<u>`, a
  highlight, written by us) gives the underline kept, the colour moved
  to the palette's nearest, and the highlight's name said; a grey and a
  black give "Automatique".
- The palette: each colour at least 3.6:1 on `#FFFFFF` and on
  `#181D2B` (a unit test on its constants).
- The editor's model, unit tests: insertions and deletions across runs,
  Enter and Backspace in lists, numbering, undo and redo with formats.
- The underline's layout: underlined runs and links over wrapped lines,
  accents and emoji, each line under its glyphs, compared with the
  editor's own drawing in a `shots::` capture.
- Paste: HTML fixtures (a styled page, a word processor's markup,
  written by us) mapped to the list.
- The window, through the simulator: each key toggles its format and
  the bar says it; the accessible names and states; `shots::` both
  themes and languages, beside the mockup's S44.
- The bench: a mail with every format sent to the bench's SMTP and read
  in our reader; its plain part alone holds every word, `- `, `1. `,
  `> ` and the links' addresses, and no colour.
- `gmail::` (#152): a draft with every format saved to Gmail and read
  back the same.

## 5. The mockup: its "Au Sprint 10" view

A new view, **"Au Sprint 10"**, after "Au Sprint 9": Sprint 9 plus this
spec, its scenarios in a new group "Écrire mieux (Sprint 10)":

- **S42 "Ta signature de Gmail"**: Travail's writing settings (Nom
  affiché, the addresses, the signature of the address chosen, its
  preview); "Reprendre ta signature de Gmail" and what it found, its
  image from Google named; "La garder"; a pasted HTML with what was
  removed; a new message with the signature under the text.
- **S43 "Écrire depuis une autre adresse"**: Travail's addresses
  (contact@ found in Envoyés, factures@ typed and checked); a reply to
  a mail written to contact@, De on contact@ with its signature; the
  menu; De switched, the signature swapped. No address at another
  provider anywhere (choice 5).
- **S44 "Mettre en forme"**: a new message with bold, underline, a
  colour, a list, a link, the bar's states following the caret; the
  palette open; a link being added; "Texte brut"; a draft edited on the
  phone, with what was dropped said.

Links: `#s=42&v=s10&t=light&do=0,1` (a scenario, the view, the theme,
its steps); `&desk` the window alone. The view stays in French, as
every view does.

## 6. The path to real mail

- **The test account first** (#152): an alias added and verified in
  its Gmail settings, and a signature with a logo set there, then a
  mail sent from Gmail's page (by the maintainer, outside the
  repository); then the import, a send from the alias, a draft with
  formats, each checked on Gmail's page and the phone.
- **Then his real accounts, read-only first**: the import and the found
  aliases only read the copy; he looks at what they found before
  anything is kept or sent.
- **Then a real send**, by his hand, from an alias, to himself.

## 7. Left for later

| What | When |
|---|---|
| The signature and the aliases kept current from Gmail's settings, through the API's settings scope | with our own Google sign-in (#16), someday, maybe |
| A signature changed for one mail only | when asked |
| Agents choosing De, or writing formats (`create_draft`'s `from`, an HTML body) | when asked |
| Headings, fonts and sizes, a highlight, any colour, alignment, images in the text, tables | when asked (they need our own editor widget on iced's rich text) |
| A Google Workspace account's other domains (secondary or alias domains) typed before Gmail sent from them: without the API only the account's own domain, and those Gmail already sent from, are known (section 3.1, #195) | when asked |
| Templates, spell checking, sending later | when asked (writing.md section 17) |

## Settled here, and why

Technical choices the docs settle, said so the maintainer can disagree:

1. **No Gmail API.** GOA's token answers 403 to it (0002), and our own
   Google sign-in is someday, maybe (#16): what Gmail's settings hold is
   read from the mails Gmail wrote, which the copy already has.
2. **Gmail's Message-ID marks what Gmail wrote**: `@mail.gmail.com` is
   Gmail's; ours never is. Both the import and the aliases rest on it.
3. **Gmail's own markup** for the signature (`gmail_signature`) and the
   quote (`gmail_quote`): Gmail's page and app treat ours as theirs.
4. **Images inside the mail, with a new Content-ID each time**: a
   recipient fetches nothing; no clash with a forwarded mail's parts.
5. **The window fetches, the background process keeps**: the window
   already has the reader's image worker and its rules; the one writer
   stays the one writer.
6. **A draft changed elsewhere is not rewritten by opening it**: only
   his change sends a new version, so the phone's formats are not lost
   by a look.
7. **The editor's marks are real text** (`• `, `1. `, `> `): the
   highlighter cannot draw what is not in the text, and the plain part
   says the same.

8. **No address at another provider** (choice 5): Gmail stops sending
   as third-party addresses in January 2027 (CONT-01); offering one now
   would offer what stops in weeks.
9. **Five colours, about 4:1 on white and on dark at once**: the most
   one colour can have on both, so that a colour he picks reads on
   Gmail's page and on a dark reader alike; no black or grey, which
   "Automatique" already is.
10. **Underline drawn over the editor from a second layout**: iced's
    highlighter has no underline and `text_editor` no glyph positions;
    the editor growing with its text makes a layout beside it exact
    (the spike checks it to the pixel).

## Choices, confirmed

The maintainer's answers, 2026-11-29:

1. **A signature for each address**; an alias without its own takes
   the account's (section 2.1).
2. **In the composer, a block under the text**, drawn as sent, ✕ for
   this mail, swapped when De changes; #151's plain signature moves
   there too (section 2.6).
3. **A signature changed on Gmail**: he takes it again by hand (section
   2.2).
4. **The aliases**: found in Envoyés and ticked by him; one typed by
   hand is checked by a mail he sends himself from it (section 3.1).
5. **Aliases at another provider** (not gmail.com, not his Google
   domain): **not offered at all**, neither in De nor in the settings
   (section 3.1). On a Google Workspace account (2026-11-30, #195): an
   address at another domain of the same Workspace is offered when
   Gmail itself has already sent a mail from it (found in Envoyés among
   the mails Gmail wrote, Message-ID `@mail.gmail.com`) and he ticks
   "Proposer"; the From check after each send still catches one Gmail
   rewrites. A gmail.com account still offers Google's consumer domains
   only; an address at another domain typed but never found stays
   refused.
6. **The formats**: bold, italic, bulleted and numbered lists, links,
   quotes, **plus underline and a text colour**; the spec picks the
   palette (section 4.1); the plain part drops colour.
7. **The editor**: iced's `text_editor`, the formats kept beside the
   text, after the half-day spike (section 4.2).
8. **A new mail starts formatted**; a reply to a mail with no HTML part
   starts in plain text; plain text stays possible for each mail
   (section 4.3).
9. **No format bar in the signature's text** (2026-11-29): the text of
   a signature stays plain; a rich signature comes from Gmail
   ("Reprendre ta signature de Gmail"), from HTML pasted, or from an
   image (section 2).
