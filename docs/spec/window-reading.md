# Sprint 5: the window, reading

Status: **approved** by the maintainer (2026-11-22). Tickets:
[sprint-5-tickets.md](sprint-5-tickets.md). The reference is the
approved mockup ([mockups/index.html](../../mockups/index.html): its "Au
Sprint 5" view and the scenarios it marks), with the maintainer's
answers on it (#58) and his later feedback. Built on decisions
[0001](../decisions/0001-language-and-ui.md) (iced, our own kit, our own
AccessKit tree), [0003](../decisions/0003-html-rendering.md) (Blitz in a
reader process without network), [0006](../decisions/0006-sign-in.md),
spikes 1–5, and Sprints 2–4 ([foundations](foundations.md),
[copy](copy.md), [search-mcp](search-mcp.md)), which it extends.

**Amended** (2026-11-26, #173 and #174, the maintainer's choices in
"Choices, confirmed (#173, #174)" at the end): section 6's column, the body's width and the mail's colours
in the dark theme ("The column", "The body's width", "Colours"), their
tests (section 16). The
reference is the mockup's scenario 35, in its "Au Sprint 8" view (and
"Complète" for what waits).

## In one page

hocus-owl gets its window, **`hocus-owl-window`** (iced), started by
`hocus-owl` without argument. Each account is apart: a room in the
sidebar, the whole window in its colour, its inbox by date with
automated mail **folded by source**. A **reader** draws every body
through **`hocus-owl-reader`** (Blitz, a process of its own, no
network). Sprint 4's **search** gets chips and a scope; sheets **add**
and **set** accounts; every account state is said in plain words with
what to do. The background process gains a **tray icon** with a blue or
red dot, the requests the window needs, the **facts** a row shows
(automated, written to you, its fold, its authentication, its deceptive
links). The index keeps Sprint 3's visible text (from styles).

The window **only reads**: it opens the stores read-only, asks the
background process for everything else, and changes nothing on any
server; opening a mail does not mark it read (Sprint 6). No triage, no
writing, no bubbles: absent, not greyed. The `dev` commands go.

| Scenario | What this sprint gives it |
|---|---|
| S1, S2, S3 | "Ajouter un compte" (the desktop's accounts or an IMAP server), "Avant de copier", the copy panel; accounts apart; on-demand accounts caught up when opened |
| S4, in part | Each refused sign-in in words, naming the account, with what to do; reconnecting (the notification is Sprint 8's: [daily-use](daily-use.md) section 4) |
| S8, in part | Automated mail folded by source, counted, opened, every mail read ("Ranger" and the detail an agent adds are Sprint 6's) |
| S21, S22, S23 | Search with chips, scope and years; offline reading and search |
| S31 | Remote images off, links' real targets, plain text on `t`, hidden text counted, the two checks |
| S32, S33 | Account settings, agents' read rights, set apart by rule, sender, domain or hand, the kill switch, removing an account |

## 1. Programs and crates

| Crate | Builds | In Sprint 5 |
|---|---|---|
| `owl-window` | `hocus-owl-window` | **New.** The window (iced 0.14, wgpu; tiny-skia where no GPU works), its kit in `src/ui/` |
| `owl-reader` | `hocus-owl-reader`, lib | **New.** The reader process (Blitz); as a library, its protocol and client |
| `owl-words` | lib | **New.** The words, French and English; `Lang` |
| `owl-facts` | lib | **New.** What a row says of a message: rules as data, no I/O |
| `owl-store` | lib | Migration 0006; the read-only API the window uses |
| `owl-link`, `owl-daemon` | | The window's requests and events, the tray, live settings, the facts' rescan |
| `owl-cli` | `hocus-owl` | Without argument, the window; `dev` and `copy` removed |

The window never depends on `owl-sync`, `owl-imap` or `owl-secrets`;
iced and Blitz stay out of the daemon, the CLI and the MCP server (the
daemon runs the reader as a program).

## 2. The window's process

- **Start.** `hocus-owl` runs `hocus-owl-window` from beside itself (so
  does the desktop file). With no daemon answering its hello (`window`),
  the window starts `hocus-owl-daemon` from beside itself, detached, and
  waits up to 5 s, else says so with "Réessayer". Closing the window ends
  it alone, once the composer's draft is saved (5 s at most); the daemon,
  the copy and the tray go on. It keeps nothing on disk.
- **One window.** A second `hocus-owl` asks the daemon `show_window`,
  which tells the window (`show`: it asks for focus), or starts one when
  none is connected; the tray does the same, but closes a window in
  front (section 11).
- **Its frame.** Title and app id `hocus-owl`. The desktop's own title
  bar (server-side decorations) stays above the window. Under it,
  hocus-owl's header strip, as the mockup's: the owl on the account's
  colour, the account's name and address, the search field, the state's
  pill, and ✕ at its right end. Where the desktop draws no title bar, it
  is the frame (#209, 2026-12-07): a press on its empty space (not the
  field, the pill or ✕) moves the window; ✕ ("Fermer la fenêtre", the
  kit's icon button) closes it as the desktop's close does.
- **Reading.** Each store is opened read-only (`mode=ro`, `query_only`)
  on blocking threads, through `owl-store`'s reader API: Sprint 4's
  queries with the user's audience (agents go through the link, where
  their rights apply). A blob whose hash does not match shows as damaged
  and is reported (`damaged`); the daemon marks it. The window never
  writes a store, the configuration or the keyring, and never blocks its
  loop: SQLite, blobs, the reader and the link come back as messages.
- **Following.** On `changed`, what is on screen reloads (once a frame at
  most), keeping the selection and the scroll; `sync` and `accounts`
  redraw states and settings. If the daemon goes, a banner says so, the
  stores stay readable, and the window reconnects every 2 s.

## 3. The kit, the theme, the words

**The kit** (`owl-window/src/ui/`), built as Hocuspanda's shell's (its
decision 0005, bar.md "The shell's widget kit"): iced's stock widgets
and a few components of ours at the mockup's sizes, shared by every
surface; a canvas only where the look draws (the copy's ring, the dots).

| Component | From the mockup |
|---|---|
| `Text` | iced's text with our ellipsis, by measuring (spike 1); file names cut in the middle (CONT-23) |
| `Avatar`, `Button` | initials on the name's colour, square for automated senders, the unread dot; primary, plain, ghost, warning, small, with icon and key hint |
| `Room`, `Place` | an account in the sidebar; a list (icon, name, count) |
| `CopyPanel` | the copy's three steps, counts and bar, its note, the 24 hours' budget, Pause or Reprendre |
| `Banner`, `Pill`, `Line` | info, warning or done, with actions; the header's state; a one-line fact in the reader |
| `Row`, `Fold`, `DayHeader`, `VirtualList` | section 5 |
| `Chip`, `Seg` | a search part with ✕, a row's chip; the search's scope |
| `Sheet`, `Choice`, `Field`, `Facts` | a modal with step dots; radio and check cards; inputs, password inputs; the key and value grid |
| `MessageHead`, `Attachment`, `StatusLine` | a message's head, open or folded; an attachment's card; a link's real target |

**Theme and fonts.** Light and dark, the mockup's tokens as constants.
"Apparence" (section 9; Sprint 12, #247, mockup S55) chooses: "Comme le
bureau", a new configuration's, follows the desktop through the
Settings portal (`color-scheme`), live, and is light when the desktop
says neither (no preference, a portal without the key, no portal);
"Clair" and "Sombre" hold whatever the desktop says. The choice is one
value of the configuration (`[window]` `appearance`: `desktop`, `light`
or `dark`), written by the background process and told in `accounts`:
the window that asked and any other follow its event at once, the mail
shown drawn again by the reader in the new theme, and the window reads
it again at each start, light or as the desktop until the background
process answers. The account's colour gives the accent and its text
variant, darkened to read at 4.5:1. The mockup's motion, none with
reduced motion. Bundled fonts (SIL OFL 1.1, with their notices):
Manrope (interface), Literata (subjects, plain mail), Unbounded
(counts), the weights used only; the reader gets them, and aliases from
Arial and Helvetica to Liberation Sans or the bundled sans (spike 4).

**Words** come from `owl-words`: `words/fr.toml`, `words/en.toml`, the
same keys, compiled by a build script that stops on a missing key, a
stray placeholder or a missing plural (Hocuspanda's `hocus-words`, read
and ported). The language is the session's (`LC_ALL`, `LC_MESSAGES`,
`LANG`: `fr*` French, else English). French as the mockup's: "tu",
narrow no-break spaces, `8:31`, `jeu. 26 nov.`. The daemon sends states
as codes (section 14); the CLI and the MCP server stay English.

**No filler** (the maintainer's rule): a banner says what happened and
offers the action, a sheet asks, a line states a fact. So the mockup's
reassurances ("Rien n'est perdu…", "hocus-owl ne voit jamais ton mot de
passe"), lists' subtitles and explaining boxes are not built. "Gmail"
is said only of a Gmail account (`X-GM-EXT-1`); else "le serveur".

## 4. The layout and the sidebar

Three columns: sidebar 232 px, list 400 px, reader. Under 860 px the
sidebar goes and the list or the reader fills the window (the reader
with a back button); accounts stay on Alt+1…9.

**The sidebar**: "Comptes" with "+", the accounts that notify or show in
the window; "À la demande"; "Copies gardées" (section 9). An account's
settings open from its own row: a gear after the row's marks, a control
of its own that says "Régler <compte>" on hover and to screen readers,
and opens that account's sheet (section 9) without opening the account.
The gear shows on the open account's row and on the row under the
pointer; the other rows keep their whole width, and no line under the
accounts says "Régler". The gear is pressed by the pointer or a screen
reader: no row takes the keyboard's focus (no Tab order in the window
yet), and the keyboard opens the open account's settings with Ctrl+`,`
(section 12; #275, 2026-12-17). Then the open account's places: Boîte
de réception (unread count, red when an important mail is unread),
Envoyés, Tout le courrier (its count), "Pas pour les agents" (with its
count, when agents read "all but set apart" and something is), then
Corbeille (never counted; triage.md, section 11) and Spam (spam.md,
section 2), each where the account's server has it. At the bottom, the
copy panel while it runs, and "Ouvrir <compte> dans Gmail" for a Gmail
account.

**A room's right side**, the first that applies: a warning (a state
needing the user), the copy's ring, pause (paused, waiting, our budget),
offline, a spinner (connecting); else bell-off (on demand), the red
count of unread important mail or a blue dot (notify), the unread count
(window only). Its line: the state's short words, "relevé à 8:40" (on
demand), else the address. **No account yet**: the add sheet opens at
once, without "Annuler".

## 5. The list

**Lists**: the inbox (`\Inbox`, or INBOX), Envoyés (`\Sent`), Tout le
courrier (all but trash and spam), "Pas pour les agents", Corbeille
(triage.md, section 11), Spam (spam.md, section 3), search results
(section 7). Conversations newest first, under day headers (Aujourd'hui
with the date, Hier, Cette semaine, Plus tôt; in search, older years).

**Virtualised** (spike 1): the window loads a list's entries
(conversation, newest date, fold, whether it has chips), a few bytes
each, with heights from their kind alone; prefix sums give the range on
screen, and only those rows, a screen above and below, are built and
filled from the store in pages of 100. A reload keeps the first visible
conversation in place. Budget: a frame while flinging 50,000
conversations, and a `j`, under 16 ms on Mesa's CPU Vulkan (spike 1:
7–8 ms).

**A row**: the avatar with the unread dot; who (the sender, "À : <nom>"
in Envoyés); the message
count; in an all-accounts search, the account in its colour; "suspect";
the red dot; the time (`8:31`, `hier`, `mar.`, `19 nov.`, `19 nov.
2023`). Then the subject in bold and the snippet, or "texte pas encore
copié". Then, when one applies: "pas pour les agents", "plus sur Gmail ·
gardé ici" (SYNC-01), "trouvé dans le texte de <pièce jointe>".

**Important, the red dot**: in Sprint 5, a person writes to you
directly: the account's address (dots rule) in To, the sender not you,
the message not automated (section 14). The reader says it ("Important :
Gérard t'écrit directement"). A suspect mail (both checks, section 6)
is never important: no red dot, no line, never red in the tray. Your
rules and the assistant's mark come with Sprint 6. An important mail is
never folded.

**Folds** (S8), generic only: nothing is specific to a population of
senders (no list of known senders, no forge's own headers). In the
inbox, automated mail (section 14) from the same **source** folds into
one entry, at its newest mail, as soon as two or more conversations
share it; one alone stays a row. The source is the `List-Id` when there
is one, else the sender's address. The fold's title is the source as
the headers name it: the `List-Id`'s phrase, else the sender's display
name, else the address; then its count, and under it the newest mail's
subject. No count by kind: that detail is not in generic headers, so the
client does not guess it. **An agent may add it** through MCP with
Sprint 6's gestures (a label or an annotation on the fold's mails); the
line under the title is kept for it, and shows it then. Opened (click,
Enter, →) a fold lists **all** its mails, never "et N autres", each
opening in the reader. Search, Envoyés and Tout le courrier are not
folded. Folded unread mail makes the tray blue, never red. **Selecting** opens in the reader; there are no checkboxes.

## 6. The reader

**A conversation**: its subject (Literata), its lines of fact, then its
messages oldest first, the last open, the others folded to one line
(sender, the text's start, date, a clip) and opened by a click or Enter.
The lines, each when it applies: "Important : <raison>"; "Non lu"
(unread on the server); "Pas pour les agents : <raisons>" with "Régler"
(search-mcp.md section 7's reasons in words); "Plus sur Gmail :
supprimé ailleurs, gardé ici"; in a search, "Trouvé dans le texte de
<nom> : « … »", the words marked (Sprint 4's `read_attachment_text`);
"Ouvrir dans Gmail" (Gmail accounts: the conversation's page, from its
`X-GM-THRID`).

The toolbar: "Texte brut" (`t`, HTML mail) and "Pas pour les agents",
pressed when set apart by hand, whose popover offers "Ce mail", "Tout ce
qui vient de <adresse>", "Tout ce qui vient de @<domaine>" (not for
public webmail domains, a list as data): Sprint 4's `set_apart`, or the
account's senders. Pressed again, it undoes the mail's own choice.

**Every body is drawn by the reader process**: HTML as sent, plain text
as HTML we generate (paragraphs, quote levels, signature, links), so
selection, links and accessibility work one way. What the client says
about a mail (sender, authentication, images, targets, warnings) is
drawn by the window, outside the mail (CONT-12).

**The reader process** (decision 0003, spikes 4 and 5) is started by the
window for its life, and again if it dies. It first enters new user and
network namespaces; where the system refuses (some distributions
restrict user namespaces) it runs without, logs it once, and `hocus-owl
status` says so: no network code and the cleaning step remain. Empty
environment, `RLIMIT_AS` 2 GiB, parent-death signal, only its pipes; it
opens no file but fonts. It **cleans** by spike 4's step and decision
0003's added rules (`cid:` from the parts the window sends, every other
URL to nothing, a base URL leading nowhere, refused fetches answered at
once and empty, placeholders of the images' declared shape). It **lays
out** at the body's width, a wider mail scaled to fit down to 0.6, then
scrolled sideways (CONT-60), in the colours "Colours" says (CONT-59);
plain mail in Literata.

**The column** (#173). The conversation is a column centred in the
reading pane, **908 px at most** (it was 720): 32 px margins, the heads'
44 px indent and **a body of 800 px at most** (it was 612). All of it
follows that width: the subject, the lines of fact, the suspect box,
each message's head and lines (remote images, hidden text), its body
and attachments, "Ta réponse · <état>", "Répondre à <prénom>…" and a
reply's composer. In a narrower pane the body is the pane less 108 px
(120 at least), as before: a pane under 720 px looks as it does today.
The column is whole from a pane of 908 px, a window of about 1,540 px
with the sidebar and the list.

**The body's width.** The window gives the reader the body's width
(`load`'s `width`, as today); the reader lays out in it:

- **Designed mail** ("Colours") on its card, the body's whole width. A
  layout made for 600 px keeps its size and sits where the mail puts it:
  centred when it centres itself (`<center>`, `align="center"` on a cell
  or on the table, `margin: 0 auto`), on the left otherwise, as in Gmail.
  The card's stylesheet adds HTML's rule `table[align=center] {
  margin-inline: auto }`, which Blitz's defaults lack (its `align` only
  sets `text-align`).
- **Text**: plain mail, the `t` view and text mail ("Colours") keep
  today's measure, a page **612 px wide at most** (plain mail's lines
  about 75 characters of Literata at 16 px; 105 at 800 px). What is
  wider in it (a table, an image of a fixed width) widens the page, up
  to the body's width, before anything is scaled. The window's fallback
  text (the `text/plain` alternative when the reader is down) keeps the
  same measure.
- A page wider than the body is scaled to fit, down to 0.6, then
  scrolled sideways, as before (CONT-60).

**Colours** (#174, CONT-59). After cleaning, the reader sorts each HTML
mail by what it will draw, in one pass over the cleaned body's
attributes and the stylesheets it keeps: declared values, not computed
ones (a rule that matches nothing still counts). The `<body>`'s own
`bgcolor`, `text`, `link` and `style`, which the cleaning's fragment
loses today, are read from the mail first and put on the card's box: a
mail coloured by its `<body>` alone is drawn in its colours.

1. **Dark styles**: a `color-scheme` naming `dark` (the meta or the
   property) or a `prefers-color-scheme: dark` block. As today: its own
   dark styles in the dark theme, on a card without paper (its rim
   only); its light ones in the light theme.
2. **Designed**: a `color-scheme` of `light` alone, or **a background**:
   a `bgcolor`, a `background` or a `background-color` (inline, or in a
   kept rule, `@media` blocks included) of any colour but white
   (`white`, `#fff`, `#ffffff`, `rgb(255,255,255)`) or transparent
   (`transparent`, an alpha of 0, `none`). As today: as authored on its
   paper card, `#FFFFFF` in the light theme and `#F7F7F5` in the dark
   one; a highlighted word is a background too.
3. **Text mail**: everything else, a mail that sets no background: most
   mail people write (Gmail, Outlook, Apple Mail), most notifications
   from forges. Text colours, images and lines do not make a mail
   designed. Drawn as plain mail is: on the pane, within plain mail's
   margins, without a card or its rim:
   - **Light theme**: as authored (its colours were chosen for white);
     what it leaves unset is the theme's (text `#1D2230`, links
     `#2F5BD3`).
   - **Dark theme**: what it leaves unset is the theme's (text
     `#E7E9F0`, links `#8FB3FF`); **each colour it sets keeps, on the
     theme's background, the contrast it had on white**: text, links,
     borders and the engine's own defaults (an `<hr>`'s grey), the
     theme's text's 13.9:1 at most. Its OKLCH lightness moves, its hue
     stays; a grey takes the theme's tint. So black, `windowtext` and
     Gmail's `#222` end as the theme's text; Outlook's `#1F497D` a light
     blue at 9.1:1; a signature's `#888` stays muted (3.5:1); Gmail's
     quote bar `#ccc` stays a faint line (1.6:1); a red stays red. White
     backgrounds, the default written out, are not drawn. `<font color>`
     and the `color` attribute, which Blitz 0.3.0-beta.4 does not draw,
     become `color` declarations first, in both themes.
   - **Hidden text stays hidden** (CONT-18): text that did not stand out
     from white keeps that contrast on our background; the count is the
     same in both themes, and nothing of it is drawn readable.
   - **Images** are never inverted nor recoloured, and keep behind them
     the white they were made for (`background: #fff` under each image):
     a transparent logo's dark letters stay readable, a photo covers it.
     Remote images' grey placeholders as today.

The reader rewrites the colours in its cleaning step, before layout; the
protocol does not change, nor does the window beyond its column.
**"Adapter les couleurs"** for a
designed mail (CONT-59: per message, remembered per sender) is not in
this lot (choice 4 at the end); the mockup's "Complète" view shows how
it would look.

**Its protocol**, on stdin and stdout: frames of a length, a kind and a
payload, control in JSON, pixels raw.

| Window → reader | Reader → window |
|---|---|
| `load {doc, html, parts, images, width, scale, theme, plain}` | `laid_out {doc, height, remote, hidden_chars, links: [{text, target, deceptive}], tree}` |
| `paint {doc, y, height}` | `tile {doc, y, w, h, rgba}` |
| `pointer {doc, x, y, kind}`, `focus_link {doc, index}` | `hover {doc, link}`, `selection {doc, text}`, new tiles |
| `drop {doc}` | `error {doc, code}` |

`plain` is the `t` view: html2text of the cleaned page, links numbered
and listed with their real targets, "(le texte dit <domaine>)" after a
deceptive one. Tiles are 512 px high, painted as the reader scrolls,
kept by the window up to 64 MB; `tree` is the body's AccessKit subtree.
Budget: a 300 KB newsletter's first tile under 100 ms, a short mail's
under 30 ms (spike 5: 90, 29). If the reader dies mid-mail, the
`text/plain` alternative shows, else "Ce mail ne s'affiche pas" —
"Réessayer".

**Remote images** stay off: "Images à distance bloquées (6) — Afficher
pour ce mail · toujours pour <adresse>". "Pour ce mail" lasts until the
window closes; "toujours" asks the daemon (`allow_images`) to add the
sender to the account's `images-from`, and is offered and honoured only
when the message's DMARC passes for its From (CONT-07) and it is not
suspect. Shown: "Images à distance affichées pour ce mail" (or "pour
<adresse>") — "Les bloquer à nouveau". The window fetches them on a
worker (`http(s)` only, no cookie, no Referer, 10 MB and 15 s an image,
six at once) and hands the bytes to the reader; never before the
gesture.

**Links.** Hover or keyboard focus shows the real target in the status
line, its registrable domain emphasised, and "Le texte dit <x> ; le lien
mène à <y>" for a deceptive one (CONT-13); known tracking redirectors (a
list as data) are named, not called deceptive. Clicking a deceptive link
opens "Ce lien ne va pas où il le dit" (what the text shows, where it
leads; "Ouvrir quand même", "Ne pas ouvrir" by default); other links
open in the browser through the OpenURI portal (`xdg-open` without one).
Only `http(s)` is clickable; `mailto:` waits for Sprint 7 (CONT-14),
moved to Sprint 8 by its MVP cut ([daily-use](daily-use.md) section 6.2).
**Hidden text** (CONT-18): "Texte caché : 412 caractères", counted
from the reader's layout for display; never shown. The index keeps
Sprint 3's visible text (from styles).

**A suspicious mail** (S31): two local checks, no model.

1. *Authentication failing*: SPF, DKIM or DMARC failing in the account's
   own server's `Authentication-Results` (Gmail: the topmost with
   authserv-id `mx.google.com`; elsewhere the topmost naming the IMAP
   server's domain, and only if it sits above every `Received` field:
   the last hop added it, a sender's forged one is always below; any
   other copy ignored).
2. *A deceptive link*: its visible text is an address or a domain, its
   target's registrable domain differs (redirectors excepted).

Both: the row's "suspect" chip and, above the body, a box with the two
facts (the failing results; the text's and the target's domains). One
alone: that fact as a plain line in the mail. Both are stored with the
message (section 14).

**Attachments**: a card each (CONT-23's display name, a badge from the
extension and the content, the size, Sprint 3's text status in the
mockup's words, "texte lu ici, cherchable" to "chiffré : son nom
seulement"). "Ouvrir" hands a private copy
(`$XDG_RUNTIME_DIR/hocus-owl/open/`, `0700`) to the desktop's
application through the OpenURI portal, never for executables, scripts
or `.desktop` files; "Enregistrer…" uses the FileChooser portal,
Téléchargements by default, never over a file. All from the copy.

**A header-only message**: its head, "Seul son en-tête est copié." and
"Le copier maintenant" (`fetch_now`, in the 24 hours' budget); while the
copy is stopped, the state's short words instead. **A damaged message**:
"Ce mail est abîmé : des parties peuvent manquer" over what could be
read (CONT-20). **An encrypted one**: "Message chiffré" (CONT-16).

## 7. Search

The header's field, "Chercher dans <compte> : des mots, from:,
has:attachment, after:mars 2024…": `/` focuses it, Enter runs it (never
while typing, decision 0004), Escape goes back to the inbox. `owl-query`
parses; `owl-store` runs it in the window, per account (Sprint 4's
language, results and paging, the user's audience).

- **The head**: "<n> conversations" and the scope, "<m> messages", one
  chip per part in the mockup's words ("de thermia", "avec pièce
  jointe", "avant 2024", "sauf ritter", "« revue de sprint »", "fact…"),
  each ✕ removing its span and running the query again; "Effacer".
- **The scope**: a `Seg` of the accounts and "Tous les comptes", the
  current one first; all accounts merges each one's results newest
  first, each row naming its account. A kept copy is searched when it is
  the current account.
- **Results**: unfolded rows, by day this year and by year before, each
  year with its count (S22). Offline, the same (S23).
- **Errors**: "Pas lancée", the query with the faulty span underlined,
  the parser's words (now in the catalogue). Under an error and under
  "Rien pour « <requête> »", the operators' list, as the mockup's.

## 8. Adding an account

Three steps in one sheet (decision 0006; the mockup puts the desktop's
accounts and any IMAP server on equal footing).

1. **Which account.** "Un compte des comptes en ligne de GNOME":
   GNOME's accounts with mail (`desktop_accounts`), address and "Gmail"
   or "Google Workspace", those added greyed. "Ton compte n'y est pas ?
   L'ajouter aux comptes en ligne de GNOME" starts GNOME's Settings
   there (`XDG_CURRENT_DESKTOP=GNOME` outside GNOME, spike 12) and waits
   for the daemon to report it. No GNOME accounts: no block. Then "Ou un
   serveur de courrier": **"Un serveur IMAP"**, address, server,
   password. The server is **found from the address** by the daemon
   (`find_server`): `gmail.com`, `googlemail.com`; DNS SRV `_imaps._tcp`
   (RFC 6186); an MX at Google gives `imap.gmail.com`; else
   `imap.<domain>:993`; the candidate is tried (TLS, `CAPABILITY`)
   before it shows, "trouvé depuis l'adresse", still editable; no
   third-party lookup service. A Gmail address adds "Gmail demande un mot
   de passe d'application" and "Le créer". "Se connecter" asks
   `try_sign_in`: the daemon signs in and starts the survey (copy.md
   section 6), writing nothing, the password in its memory only; a
   refusal shows copy.md section 5's words under the fields.
2. **"Comment l'appeler ?"** "Connecté à <adresse>"; Nom (required),
   Couleur (the mockup's six), "Ce compte": "Me prévient" (the tray's
   dot), "Dans la fenêtre seulement", "À la demande" (caught up when
   opened and every 30 minutes, never in the tray); under them the
   survey, a spinner then "<n> mails, <taille>". "Suivant" asks
   `add_account` with the attempt, name, colour and mode: only now are
   the store, the configuration and the keyring written, the id from the
   name. Closing the sheet before drops the attempt and its password.
3. **"Avant de copier <nom>"**: the survey's facts as the mockup lays
   them out (what, since when; where and the disk's free space; the
   space; the time of each phase at 2 GB a rolling 24 hours), "Sur
   Gmail : rien ne change" (S1), the server's storage (a warning above
   90%), All Mail hidden. "Commencer la copie" (`start_copy`), "Pas
   maintenant" (the copy waits), "Retour".

**Reconnecting** (S4) is step 1 for that account: GNOME's accounts and a
wait until the daemon sees it sign in (`reconnect`), or a new password
(for Gmail, "Créer un mot de passe d'application" first). Then "<nom>
est reconnecté"; the copy resumes where it was.

## 9. Account settings

"Régler <compte>", a sheet in the account's colour, in three parts
(Sprint 12, #245; mockup S54). It opens on "Le compte"; a refusal shows
the part that holds what was asked.

- **The connection**, above the parts and whatever the part: address,
  how it signs in, state, size, "Se reconnecter" (a plain server's
  servers and "Modifier les serveurs", opening.md section 3.3).
- **The parts**: "Le compte", "Écrire", "Les agents", a `Seg` across
  the sheet's width, the one shown in the account's colour; one is shown
  at a time. What was typed in a part and not yet sent stays typed when
  another is shown, and is sent as the sheet closes.
- **"Le compte"**: **Nom**, **Couleur** (the window follows at once),
  **"Ce compte"** (the three modes); on a plain server, "Ranger" (where
  its mail, its sent mail and its drafts go); "Retirer <compte> de
  hocus-owl" (below).
- **"Écrire"**: "Tes adresses", "Nom affiché" and the signature of the
  address picked ([writing](writing.md) section 12,
  [richer-writing](richer-writing.md) sections 2 and 3).
- **"Les agents"**: **"Ce que les agents (MCP) peuvent lire dans
  <compte>"**: "Tout", "Tout, sauf ce qui n'est pas pour les agents",
  "Rien" (a new account's); "Ce qu'ils peuvent faire", unless they read
  nothing, and "Jamais : envoyer, supprimer". With "Tout, sauf…": "Les
  mots de passe, codes et clés" and "Ce qui est marqué confidentiel",
  checks with one line each of what counts; "Et tout ce qui vient de ces
  expéditeurs", chips with ✕ and a field ("une adresse, ou @domaine");
  the count by reason and "Voir lesquelles".
- **"Tous les comptes"**, one framed block pinned at the sheet's foot
  with "Fermer", whatever the part: what holds for every account, a
  line each, always on the screen (#247). In a window too short for the
  sheet, the part shown scrolls alone, between the parts' titles and the
  block, its bar at its right. "Les agents" — "Tout couper"; once cut,
  "Les agents sont coupés" — "Rebrancher". "Apparence" — a `Seg` of
  "Comme le bureau", "Clair", "Sombre" (section 3), the daemon's value
  shown.
- **"Retirer <compte> de hocus-owl"**: a second step with the facts
  ("Sur Gmail : rien ne change"; it no longer connects; its password
  leaves the keyring, or it stays in GNOME's accounts) and its copy:
  "La garder, en lecture seule" (default) or "L'effacer de cet
  ordinateur" (its size). A kept copy goes to "Copies gardées":
  readable, searchable, never connected, its settings holding
  "Reconnecter le compte" and "Effacer la copie". Erasing removes the
  store's folder: the only deletion of a store, always this gesture.

Each change is a request; the daemon writes `config.toml`, applies it,
answers; the sheet shows the daemon's value, never its own guess.

## 10. Account states

From the daemon's state and `reason` (section 14): the header's pill,
the room's line, and a banner for the current account when there is
something to do or know; copy.md section 5's words in the catalogue.

| State | Pill | Banner — action |
|---|---|---|
| up to date | À jour | — |
| waiting to start | Attend ton accord | La copie de <nom> attend ton accord — Voir avant de copier |
| connecting, copying, paused | Connexion…, Copie 34 %, Copie en pause | — (the copy panel) |
| limited, our budget | Reprend vers 14:20 | — (the panel: "2 Go en 24 heures") |
| limited by the server | Gmail limite jusqu'à 14:20 | Gmail a suspendu les téléchargements de <adresse> jusque vers 14:20 |
| offline | Hors ligne | Hors ligne depuis 8:31 |
| needs sign-in (GOA asks; not in GOA; mail off in GOA) | À reconnecter | the case — Se reconnecter, or Ouvrir les comptes en ligne de GNOME, Un serveur IMAP |
| needs sign-in (password refused; app password required) | À reconnecter | the case — Créer un mot de passe d'application (Gmail), Coller le nouveau |
| unavailable (no GNOME accounts here) | Ne peut pas se connecter | the case — Un serveur IMAP |
| IMAP off in Gmail | IMAP coupé dans Gmail | the case — Ouvrir les réglages de Gmail |
| retry (connections, certificate) | Une seule connexion, Nouvel essai à 9:22 | the case |
| disk full | Disque plein | the case — Voir où est la copie |
| error (the wire guard) | Arrêté | <nom> s'est arrêté sur un bug de hocus-owl — Copier le rapport |
| All Mail hidden; quota over 90% | Copie incomplète; À jour | the case — Ouvrir les réglages de Gmail |

"Copier le rapport" copies the daemon's `report` (states, versions,
counters; no content, no address). A stopped copy's panel says
"Arrêtée : <the pill>".

## 11. The tray icon

The daemon (decision 0004) serves a StatusNotifierItem on the session
bus over zbus, registered with `org.kde.StatusNotifierWatcher` and again
whenever one appears; with none, no icon, nothing else changes. **The
dot**, over notify accounts only: **red** when one has an unread
important mail in its inbox, **blue** when one has any unread mail in
its inbox (folds included), **none** otherwise; recomputed after a
commit touching an inbox, once a second at most. The owl and its dot as
`IconPixmap` (16 to 48 px), `Status` `NeedsAttention` when red; a
tooltip line per notify account ("Travail : 2 importants non lus",
"Léo : tout est lu"). **Amended for #132** ([daily-use](daily-use.md) section 7, the
maintainer's choice of 2026-11-24): the dot says the mail **new since he
last looked** (red when one is important, amber while an account needs
signing in, blue otherwise), not unread mail; its tooltip lines follow
("Travail : 3 nouveaux, dont 1 important", "Perso : rien de nouveau",
"Perso : à reconnecter"). "He looked" is a window shown and focused, on
any account (`window_state {focused: true}`), and mail that comes while
one is focused is seen as it comes; kept across restarts
(`meta.looked_at`, `messages.arrived_at`, migration 0012). The owl itself
is kept as it is (section 8 there, #82): only its dot's colour changes.
**Activate** does what the window's state calls for (#133), as the
window last said it (`window_state`):

- **no window connected**: it is started, on the account with new
  important mail, else new mail, else the first;
- **a window behind** (others in front, minimised, on another desktop):
  it is told `show`, on that account, and comes to the front with the
  keyboard; never closed;
- **a window in front** (focused, or focused less than a second before
  the click: a panel may take the keyboard as it is pressed, before
  Activate comes): it is told `close`, and closes as the user closing it
  would, its draft saved first; the daemon goes on.

The host's token for the click (`ProvideXdgActivationToken`, called
before Activate by the hosts that have it) goes with `show`, or in the
started window's `XDG_ACTIVATION_TOKEN`, so the compositor gives it the
keyboard (xdg-activation); without one, the window asks for the focus
as it can. No menu.

## 12. Keyboard

Gmail's keys where Gmail has them, the mockup's sheet on `?`: `j`/`k`
the next or previous conversation, opened; Enter or `o` opens (a
conversation, a fold, a folded message, the focused link); → and ←
open and close a fold; `u` or Escape back to the list (Escape also
closes a sheet, a popover, the search); `/` the search; `t` an HTML
mail's plain text and back; Tab through the reader's links (and a
composer's controls; no Tab order for the whole window yet); Space, Page
Up/Down and arrows scroll the reader; Alt+1…9 the accounts; Ctrl+`,` the
open account's settings; Ctrl+C copies the selection. Sprints 6 and 7's
keys (`x e I U b z r a f c`) do nothing yet and are not in the sheet.

**How a key is read** (#280, 2026-12-18): by the character it types,
whatever it takes to type it: `#` is AltGr and `"` on a French
keyboard, Shift and `3` on a QWERTY one; `?` needs Shift on both, `/`
and the digits on a French one. A letter is its key, whatever Caps Lock
makes of it; `⇧i` and `⇧u` are Shift held with the letter's key, and
Shift with any other letter is no key. Alt+1…9 alone go by the place:
the top row's first nine keys, whatever they type (#244); the numeric
keypad's digits, Num Lock on, by the digit typed. The Plus tard
picker's `1`…`4` go by the place too (#275, 2026-12-18): the top row's
first four keys alone, which type & é " ' on a French keyboard, so that
they need no Shift there; and by the digit typed, wherever it is typed
(Shift and those keys on a French keyboard, the numeric keypad). A key
that is another key by what it types stays that key: `#` and `!`, typed
on the top row, are the Trash and Spam under the picker as elsewhere.
With Ctrl, Alt or Super held, a key is another key (Ctrl+C, Ctrl+`,`
and Alt+1…9 apart).

**The open account's settings** (#275, 2026-12-17): Ctrl+`,` opens the
settings sheet of the account open ("Régler <compte>", section 9), from
the list and the reader; in the `?` sheet under "Lire", after Alt+1…9.
The comma is read as typed: its own key on a QWERTY keyboard, the key
at that keyboard's `m` on a French one, without Shift on both. Nothing
while a sheet, the Plus tard picker, the Trash's sheet or a sheet of
the reader's has the keyboard. A field that has the focus (the
search's, the composer's) takes the key and types nothing.

**Ctrl in a field** (#284, 2026-12-19): with Ctrl held, a key is
another key in a field too: it types nothing there, `,` `;` `1` or `é`
as much as a letter, on any layout (xkb gives them their character
under Ctrl). The field still takes the key, so the window's keys stay
quiet while a field has the keyboard. The fields' own Ctrl keys do
their work (select all, copy, cut, paste, Ctrl and the arrows or
Backspace), and the window's (Ctrl+Entrée sends, Ctrl+Z, the
composer's formats). AltGr is no Ctrl: `@`, `#`, `{`, `[`, `|`, `\`
and `€` typed with it on a French keyboard are typed.

**Going to a place** (#243, 2026-12-18; the mockup's S56): `g`, then
the place's key, in the sheet under "Aller", after "Chercher": `g i`
Boîte de réception, `g b` Plus tard, `g d` Brouillons, `g t` Envoyés,
`g a` Tout le courrier (Gmail's own letters), `g #` Corbeille, `g !`
Spam (the key of their gesture). Boîte d'envoi and "Pas pour les
agents" have no key.

- It does what pressing the place in the sidebar does, no more. A place
  the account shown does not have (Corbeille or Spam where the server
  has none) does nothing: neither the place nor the key's own gesture.
- **The wait**: `g` waits 2 seconds for its key (`GO_WAIT`, on the
  monotonic clock), and is forgotten at the next key, whatever it is.
  Past the wait, or after another key, a key does what it does alone
  (`#` is the Trash's gesture again); a key that is not one of the seven
  does its own thing at once. `g` again starts the wait again. Nothing
  shows while it waits.
- Both keys go by the character typed, capitals apart: `#` is AltGr and
  `"` on a French keyboard, Shift and `3` on a QWERTY one. A modifier
  pressed alone on the way is not a key and leaves `g` waiting; with
  Ctrl, Alt or Super held, a key is another key.
- Nothing while a sheet, the Plus tard picker, the Trash's sheet, the
  search's field or a composer's field has the keyboard, as for every
  key of the list. A composer open with the keyboard out of its fields
  leaves `g` to the list, as its other keys.

## 13. Accessibility

Our own AccessKit tree, built from the model, handed to AT-SPI by
`accesskit_unix` (spike 3); Hocuspanda's `hocus-a11y` read and ported
where it holds up. The window ("hocus-owl, Travail"); the search field;
rooms as buttons (name, state, counts), each followed by its settings'
button ("Régler <compte>", there whether its gear shows or not); the
list as a list box with its size, rows on screen with their position
("3 sur 48 213"), each named by who, subject, "non lu", "important",
"suspect", time; folds expandable; the reader's subject a heading, each
message a group holding the body's
subtree from the reader process (ids namespaced, links with their real
targets), attachments as buttons; the status line and banners polite
live regions; sheets modal dialogs; the settings' parts a tab list, each
a tab named by its title, the one shown selected, what it holds a panel
of that name, "Tous les comptes" a group, "Apparence" a radio group in
it. In a sheet the keyboard types in the field that has the focus and
Escape closes: the parts, like the sheet's cards and buttons, are
pressed by the pointer or a screen reader (no Tab order in the window
yet). **Orca's two gaps** (spike 3): a
table's row and column counts and a heading's level reach AT-SPI; if
`accesskit_unix` drops them, the fix goes upstream with its test, never
a vendored copy, and meanwhile the node's name says them.

## 14. The background process's side

**The link** stays protocol 1: additions only.

| Request | What it does |
|---|---|
| `accounts` (+ event) | each account's settings: name, address, colour, presence, provider, sign-in, `kept`, agents' rights, set apart, `images-from`; for the user's programs, `appearance` (#247) |
| `desktop_accounts` (+ event) | GNOME's Google accounts with mail: id, address, Gmail or Workspace, already added |
| `find_server {address}` | `{server, found_by: gmail\|srv\|mx\|guess, answered}` |
| `try_sign_in {address, sign_in, goa_account?, server?, app_password?}` | `{attempt, gmail}`, then `survey` events; forgotten after 30 minutes or with its connection |
| `forget_attempt {attempt}` | the attempt dropped and its password wiped at once: the sheet closed, or gone back, before `add_account` (added in #73) |
| `add_account {attempt, name, colour, presence}` | Sprint 3's answer; the old form stays |
| `set_account`, `set_apart_senders`, `set_agents {on}`, `allow_images`, `set_appearance {appearance}` (#247) | sections 3, 6 and 9, written to `config.toml` |
| `reconnect {account, app_password?}` | signs in again |
| `remove_account {account, keep}`, `erase_copy {account}` | section 9 |
| `catch_up {account}`, `fetch_now {account, message}` | an on-demand account caught up now; a header-only message whole, in the budget |
| `show_window`, `report`, `damaged` | sections 2 and 10 |

`SyncStatus` gains `reason` (`goa_attention`, `goa_missing`,
`goa_mail_off`, `password_refused`, `app_password_required`,
`imap_off`, `connections`, `certificate`, `budget`, `server_limit`,
`bug`), `since` (UTC) and `checked_at`; its English `words` stay for the
CLI. **The configuration** is followed live: the window's changes apply
at once, a hand edit on SIGHUP. New keys per account: `images-from =
[]`, `kept = false`.

**`owl-facts`**, rules as data with fixtures and near misses:
*automated* (`Auto-Submitted` other than `no`, `List-Id`, `Precedence`
bulk, list or junk, `List-Unsubscribe`, a no-reply local part:
standard headers only, never a list of known senders); *direct*
(section 5); the *fold source* and its title (section 5);
*authentication* and *deceptive links* (section 6), from Sprint 3's
visible text and links.

**Migration 0006** (only adds, tested with rows): `messages` gains
`automated`, `direct`, `fold_source`, `fold_title`, `auth`,
`deceptive_links`, `facts_version`; `meta.facts_version`. Facts commit with the message's
index entry; older messages get them by a rescan, newest first, in small
batches on the writer thread (Sprint 4's way); a header-only message
gets what its headers allow, the rest when completed.

## 15. What Sprint 5 removes

`hocus-owl dev add-account` (copy.md section 11), `dev search`, `dev
agents`, `dev set-apart` (search-mcp.md section 9) and `hocus-owl copy
pause|resume`: the window replaces each on the same requests. Their
code, help, tests and `CLAUDE.md` paragraphs go; a test holds the usage
to the window, `status`, `check` and `mcp`. The line plugging the
secretary in (`claude mcp add … --scope project`), which `dev agents`
printed, moves to `README.md`; hocus-owl never runs it.

## 16. Tests

Logic is tested headless; **the look is the maintainer's, on
screenshots**, never asserted. Each new test runs 20 times in a row
under load before its merge.

| What | Test |
|---|---|
| Words | the build refuses a missing key, a stray placeholder, a missing plural; `Lang` from the locale |
| `owl-facts` | each rule's fixtures and near misses, French and English; a forged `Authentication-Results` below the server's ignored, and off Gmail one below a `Received`; a redirector not deceptive |
| Store | migration 0006 keeps every row; facts in the write's transaction; the rescan resumes after a kill |
| Daemon | each request through the link on the bench (Dovecot, the Gmail layer, the fake GOA, the private keyring): nothing written before `add_account`; an attempt dropped with its connection; removing with the copy kept or erased (folder gone, GOA untouched, keyring item gone); `fetch_now` in the ledger; `find_server` with the test's resolver; every `reason` |
| Tray | a fake watcher on the bench's bus: registration and re-registration, the dot per presence, the tooltip, Activate sending `show` (with the host's token) or `close` by the window's `window_state` and the second's grace, or starting the test's program; the window's `close` saving its draft before it ends |
| Reader | CONT-06's vectors fetch nothing, and its network namespace is not the test's when it reports one; a click gives a link's target, a drag the selection; CONT-18's fixtures count their hidden characters; CONT-12's boxes stay in their tiles; a 700 px table scaled; the plain view's footnotes; CONT-63's subtree holds the heading's level, the link's target, the table's counts, the image's text; a killed reader restarted |
| Window (iced's test simulator, a seeded store, a fake link) | the virtual list's range, a reload keeping the scroll; j/k; folds listing all their mails; each state's pill, line and banner; chips, their removal, the scope, errors; each sheet's requests in order; no image fetched before the gesture, "toujours" absent without DMARC or on a suspect mail; a deceptive link's sheet; one check a line, both the box and the chip; the AccessKit tree's names, positions, live regions |
| The column (#173) | the window's simulator: the body's width in panes of 600, 720, 908 and 1,400 px is 492, 612, 800 and 800, the column's parts as wide as it; the fallback text 612 px at most. The reader: a plain mail and a text mail in an 800 px body laid out 612 px wide; a text mail holding a 700 px table laid out wide enough for it, at zoom 1; a 600 px newsletter centred by `<center>`, by `align="center"` on its cell, on its table, and by `margin: 0 auto`, on an 800 px card at zoom 1, its table's left edge 100 px (±1) from the card's; one that does not centre itself on the left; a 1,000 px mail in an 800 px body scaled to fit (zoom about 0.79, the card's padding counted), not scrolled |
| Colours (#174) | sorting fixtures, one rule each: nothing set, `color: #000`, `windowtext`, `#222`, a white `bgcolor`, a Gmail reply (`gmail_quote`, a grey signature, a logo) and an Outlook one: text mail; a `bgcolor="#f4f4f4"` table, a `background-color` in a `<style>` rule, in an `@media` block, a highlighted `<span>`, `<body bgcolor="#111" text="#eee">` (drawn on `#111`), `color-scheme: light`: designed; `color-scheme: light dark`, a `prefers-color-scheme: dark` block: dark styles. On the tiles of a text mail in the dark theme: unset text `#E7E9F0` and links `#8FB3FF`; `#1F497D` at 9.1:1 (±0.2) and still blue; a `#ccc` border at 1.6:1; no rim; a transparent PNG with black letters: its letters' pixels as on white, its box white; a photo's pixels the same in both themes; CONT-18's white-on-white fixture as a text mail: the same hidden count in both themes, its box only the background's pixels. A text mail in the light theme: the pixels of the mail on white, without rim. CONT-59's tests as amended |
| Read-only | the window's flows over Dovecot: every HIGHESTMODSEQ and flag unchanged, the journal empty |
| CLI | the usage; `hocus-owl` starting the window, or showing the one running |

Ignored, run on purpose: the **budgets** (sections 5 and 6); Orca's tree
through AT-SPI on a private bus (spike 3's way); and the
**screenshots**, the window's screens in both themes and languages on
the mockup's invented world (a new `owl-bench` fixture), shown beside
the mockup's in each visible lot's pull request
(`OWL_SHOTS=/tmp/shots cargo nextest run -p owl-window shots::
--run-ignored only`); for #173 and #174, the reader in 1,920 and 1,366
px windows on scenario 35's three conversations (a newsletter, plain
mail, a designed mail and a text mail), both themes, beside the
mockup's. **The maintainer's acceptance**: the test account,
then the real ones; one account added through GNOME's, one through an
IMAP server; settings changed; the tray's dot; Gmail unchanged.

## 17. Left for later

| What | When |
|---|---|
| Triage, checkboxes, "Ranger" a fold, an agent's detail on a fold, undo and toasts, the Trash; "always" and "never important", the assistant's mark; what agents may do | Sprint 6 |
| The composer, replies, drafts, `mailto:`, "Nouveau message", Brouillons | Sprint 7; `mailto:` Sprint 8 ([daily-use](daily-use.md) section 6) |
| Notifications and quiet hours; the bubbles in "Me prévient" | Sprint 8: [daily-use](daily-use.md) section 1; quiet hours dropped (2026-11-25) |
| "Ce qui attend", Plus tard | with Sprint 6, if chosen |
| "Adapter les couleurs" for a designed mail in the dark theme, per message and remembered per sender (CONT-59; the mockup's "Complète" view) | a lot of its own, if chosen (#174, choice 4 below) |
| Invitation cards (CONT-28), linked files (CONT-27), signed mail (CONT-17), find in a mail, printing | when asked |

## Choices, confirmed

Approved with the spec by the maintainer on 2026-11-22.

1. The inbox is by date only in Sprint 5; "Ce qui attend" is decided later.
2. Light or dark, French or English: the window follows the desktop, with no setting of its own. Amended 2026-12-18 (#247): light or dark is the window's own choice, "Apparence" in the settings' "Tous les comptes" — "Comme le bureau" (the start), "Clair", "Sombre"; a desktop that says neither is light. The language still follows the desktop.
3. The desktop's title bar stays; hocus-owl's header strip sits under it, with no window controls. Amended 2026-12-07 (#209): the strip moves the window and ends with ✕, for desktops that draw no title bar.
4. The index keeps Sprint 3's visible text (from styles); the reader counts hidden text for display only.
5. `hocus-owl copy pause|resume` goes with the `dev` commands.
6. Folds are generic: automated mail of one source (`List-Id`, else the sender's address), from two conversations on; no list of known senders; an agent may add detail through MCP from Sprint 6.
7. What agents may do is absent from the settings until Sprint 6, not greyed.
8. "Suspect" needs both checks (authentication failing, a deceptive link); one alone is a plain line.

## Choices, confirmed (#173, #174)

The maintainer's answers of 2026-11-26: 1 to 4 as recommended, asked;
5 as recommended. What follows *Else* are the answers not taken.

1. **Text keeps today's measure.** Plain mail, the `t` view and text
   mail are laid out 612 px wide at most (about 75 characters a line);
   only designed mail grows to 800 px. *Else*: text grows to 800 px too
   (about 105 characters a line); or plain mail keeps 612 px and text
   mail grows to 800.
2. **A text mail is one without a background.** Images (a signature's
   logo, a photo, a forge's one-pixel beacon) and text colours do not
   make a mail designed; each image keeps its white behind it. *Else*:
   any image puts the mail on its card.
3. **A text mail's colours keep the contrast they had on white** in the
   dark theme, their hue kept: a red stays red, a muted grey stays
   muted, a link keeps its colour, lightened. *Else*: all its text in
   the theme's text colour and all its links in the theme's link colour,
   its own colours dropped.
4. **"Adapter les couleurs" waits** for a lot of its own, after some days
   of text mail in the dark theme, judged on real newsletters (CONT-59);
   meanwhile designed mail stays on its light card, as in Apple Mail.
   *Else*: in this lot (a line under a designed mail's head in the dark
   theme, "Adapter les couleurs pour ce mail · toujours pour cet
   expéditeur", remembered in the account's settings as `images-from`
   is); or never.
5. **A text mail has no card in either theme**, drawn as plain mail is;
   in the light theme nothing else changes. *Else*: the light theme
   keeps the card's rim.
