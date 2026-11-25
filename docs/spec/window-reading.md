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
| S8, in part | Automated mail folded by source, counted, opened, every mail read ("Lire et ranger" and the detail an agent adds are Sprint 6's) |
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
  pill; it draws no window controls.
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

**Theme and fonts.** Light and dark, the mockup's tokens as constants,
following the desktop through the Settings portal (`color-scheme`),
live; dark without a portal. The account's colour gives the accent and
its text variant, darkened to read at 4.5:1. The mockup's motion, none
with reduced motion. Bundled fonts (SIL OFL 1.1, with their notices):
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
the window; "À la demande"; "Copies gardées" (section 9). Then "Régler
<compte>" and the account's places: Boîte de réception (unread count,
red when an important mail is unread), Envoyés, Tout le courrier (its
count), "Pas pour les agents" (with its count, when agents read "all but
set apart" and something is). At the bottom, the copy panel while it
runs, and "Ouvrir <compte> dans Gmail" for a Gmail account.

**A room's right side**, the first that applies: a warning (a state
needing the user), the copy's ring, pause (paused, waiting, our budget),
offline, a spinner (connecting); else bell-off (on demand), the red
count of unread important mail or a blue dot (notify), the unread count
(window only). Its line: the state's short words, "relevé à 8:40" (on
demand), else the address. **No account yet**: the add sheet opens at
once, without "Annuler".

## 5. The list

**Lists**: the inbox (`\Inbox`, or INBOX), Envoyés (`\Sent`), Tout le
courrier (all but trash and spam), "Pas pour les agents", search results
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
out** at the pane's width, a wider mail scaled to fit down to 0.6, then
scrolled sideways (CONT-60); HTML mail on a light paper card in both
themes unless it declares dark styles (CONT-59), plain mail in the
theme's colours and Literata.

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

1. **Which account.** "Un compte des comptes en ligne de ton bureau":
   GNOME's accounts with mail (`desktop_accounts`), address and "Gmail"
   or "Google Workspace", those added greyed. "Ton compte n'y est pas ?
   L'ajouter aux comptes en ligne" starts GNOME's Settings there
   (`XDG_CURRENT_DESKTOP=GNOME` outside GNOME, spike 12) and waits for
   the daemon to report it. No GNOME accounts: no block. Then "Ou un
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

"Régler <compte>", a sheet in the account's colour:

- **The connection**: address, how it signs in, state, size, "Se
  reconnecter". **Nom**, **Couleur** (the window follows at once), **"Ce
  compte"** (the three modes).
- **"Ce que les agents (MCP) peuvent lire dans <compte>"**: "Tout",
  "Tout, sauf ce qui est mis à part", "Rien" (a new account's). "Ce
  qu'ils peuvent faire" is absent, not greyed, until Sprint 6 brings
  agents' gestures (the maintainer's answer).
- With "Tout, sauf…": "Les mots de passe, codes et clés" and "Ce qui est
  marqué confidentiel", checks with one line each of what counts; "Et
  tout ce qui vient de ces expéditeurs", chips with ✕ and a field ("une
  adresse, ou @domaine"); the count by reason and "Voir lesquelles".
- **"Les agents, dans tous les comptes"** — "Tout couper"; once cut, "Les
  agents sont coupés, dans tous les comptes" — "Rebrancher".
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
mail's plain text and back; Tab through every control, and the reader's
links; Space, Page Up/Down and arrows scroll the reader; Alt+1…9 the
accounts; Ctrl+C copies the selection. Sprints 6 and 7's keys (`x e I U
b z r a f c`) do nothing yet and are not in the sheet.

## 13. Accessibility

Our own AccessKit tree, built from the model, handed to AT-SPI by
`accesskit_unix` (spike 3); Hocuspanda's `hocus-a11y` read and ported
where it holds up. The window ("hocus-owl, Travail"); the search field;
rooms as buttons (name, state, counts); the list as a list box with its
size, rows on screen with their position ("3 sur 48 213"), each named by
who, subject, "non lu", "important", "suspect", time; folds expandable;
the reader's subject a heading, each message a group holding the body's
subtree from the reader process (ids namespaced, links with their real
targets), attachments as buttons; the status line and banners polite
live regions; sheets modal dialogs. **Orca's two gaps** (spike 3): a
table's row and column counts and a heading's level reach AT-SPI; if
`accesskit_unix` drops them, the fix goes upstream with its test, never
a vendored copy, and meanwhile the node's name says them.

## 14. The background process's side

**The link** stays protocol 1: additions only.

| Request | What it does |
|---|---|
| `accounts` (+ event) | each account's settings: name, address, colour, presence, provider, sign-in, `kept`, agents' rights, set apart, `images-from` |
| `desktop_accounts` (+ event) | GNOME's Google accounts with mail: id, address, Gmail or Workspace, already added |
| `find_server {address}` | `{server, found_by: gmail\|srv\|mx\|guess, answered}` |
| `try_sign_in {address, sign_in, goa_account?, server?, app_password?}` | `{attempt, gmail}`, then `survey` events; forgotten after 30 minutes or with its connection |
| `forget_attempt {attempt}` | the attempt dropped and its password wiped at once: the sheet closed, or gone back, before `add_account` (added in #73) |
| `add_account {attempt, name, colour, presence}` | Sprint 3's answer; the old form stays |
| `set_account`, `set_apart_senders`, `set_agents {on}`, `allow_images` | sections 6 and 9, written to `config.toml` |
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
| Read-only | the window's flows over Dovecot: every HIGHESTMODSEQ and flag unchanged, the journal empty |
| CLI | the usage; `hocus-owl` starting the window, or showing the one running |

Ignored, run on purpose: the **budgets** (sections 5 and 6); Orca's tree
through AT-SPI on a private bus (spike 3's way); and the
**screenshots**, the window's screens in both themes and languages on
the mockup's invented world (a new `owl-bench` fixture), shown beside
the mockup's in each visible lot's pull request
(`OWL_SHOTS=/tmp/shots cargo nextest run -p owl-window shots::
--run-ignored only`). **The maintainer's acceptance**: the test account,
then the real ones; one account added through GNOME's, one through an
IMAP server; settings changed; the tray's dot; Gmail unchanged.

## 17. Left for later

| What | When |
|---|---|
| Triage, checkboxes, "Lire et ranger" a fold, an agent's detail on a fold, undo and toasts, the Trash; "always" and "never important", the assistant's mark; what agents may do | Sprint 6 |
| The composer, replies, drafts, `mailto:`, "Nouveau message", Brouillons | Sprint 7; `mailto:` Sprint 8 ([daily-use](daily-use.md) section 6) |
| Notifications and quiet hours; the bubbles in "Me prévient" | Sprint 8: [daily-use](daily-use.md) section 1; quiet hours dropped (2026-11-25) |
| "Ce qui attend", Plus tard | with Sprint 6, if chosen |
| Adapted colours per sender (CONT-59), invitation cards (CONT-28), linked files (CONT-27), signed mail (CONT-17), find in a mail, printing | when asked |

## Choices, confirmed

Approved with the spec by the maintainer on 2026-11-22.

1. The inbox is by date only in Sprint 5; "Ce qui attend" is decided later.
2. Light or dark, French or English: the window follows the desktop, with no setting of its own.
3. The desktop's title bar stays; hocus-owl's header strip sits under it, with no window controls.
4. The index keeps Sprint 3's visible text (from styles); the reader counts hidden text for display only.
5. `hocus-owl copy pause|resume` goes with the `dev` commands.
6. Folds are generic: automated mail of one source (`List-Id`, else the sender's address), from two conversations on; no list of known senders; an agent may add detail through MCP from Sprint 6.
7. What agents may do is absent from the settings until Sprint 6, not greyed.
8. "Suspect" needs both checks (authentication failing, a deceptive link); one alone is a plain line.
