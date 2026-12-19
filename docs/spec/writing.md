# Sprint 7: writing

> **MVP cut (2026-11-23).** Sprint 7 is built without drafts on Gmail,
> agents' drafts, servers other than Gmail for sending, recipients'
> suggestions, the signature, the attachment-word check, dropped files,
> `mailto:` and the lines that say why a recipient is there: see
> [sprint-7-tickets.md](sprint-7-tickets.md#the-mvp-cut-2026-11-23).
> Those sections stay as the design for when they are built.

Status: **proposed**, for the maintainer's approval; his answers of
2026-11-23 are in "Choices, confirmed" at the end. Tickets:
[sprint-7-tickets.md](sprint-7-tickets.md). The reference is the
approved mockup ([mockups/index.html](../../mockups/index.html): its
"Complète (v1)" view, scenarios 16–20, 25 and 34, and its new "Au
Sprint 7" view, section 16), with the maintainer's words since. Built
on decisions [0002](../decisions/0002-sync-protocol.md) (IMAP for
drafts, SMTP for sending, never twice),
[0005](../decisions/0005-mcp-server.md) (agents' drafts) and
[0006](../decisions/0006-sign-in.md) (XOAUTH2 or an app password, for
SMTP too), spikes 2 (the composer in iced), 7 (one draft in two Gmail
clients), 11 and 12, and Sprints 2–6 ([foundations](foundations.md),
[copy](copy.md), [search-mcp](search-mcp.md),
[window-reading](window-reading.md), [triage](triage.md)), which it
extends and does not redesign.

## In one page

hocus-owl starts **writing and sending**. "Nouveau message" (`c`),
**Répondre** (`r`), **Répondre à tous** (`a`) and **Transférer** (`f`)
open a **composer** in the reader's column: plain text, its own undo,
recipients as chips, attachments, the quote folded under the reply. It
leaves from the account it belongs to and says so; a reply always from
the account that holds the conversation (CONT-01, SYNC-24).

**A draft is saved here at once**, as the user types, by the background
process (the window writes nothing). **It goes to the server** after a
pause in typing and when the composer closes: one draft on Gmail, which
the phone sees, replaced at each upload the way spike 7 proved (APPEND
the new version, then move the old one to the Trash; never `\Deleted` +
`EXPUNGE`). Before each upload and before each send, hocus-owl checks
that the version it started from is still the server's: **edited on the
phone meanwhile**, it takes the phone's version when nothing changed
here, and asks when both changed (S16). A reply's draft stays attached
to its conversation, whose row says "brouillon en cours" (S17).
"Supprimer" moves the draft to the Trash, undoable for 10 seconds: the
one deletion the rules allow, and only by the user's hand.

**Sending is not a gesture.** No gesture kind sends (Sprint 2's wall
stands): a send is an **outbox** entry, written before anything leaves,
that only the window's own connection can create, on the user's
"Envoyer". It waits a few seconds, during which "Annuler" (`z`) brings
the draft back; then the background process submits it through SMTP, on
a connection with its own wire guard. **Never lost, never twice**
(S20): offline it waits and says so; a connection cut after the message
was given leaves it "envoi incertain", settled by finding its
Message-ID in Envoyés, never by sending again; not found, the user
chooses. Gmail files the sent copy itself; a plain server gets an
APPEND to its Sent folder.

**Agents prepare drafts** through MCP (S25), under the account's
"Aussi préparer des brouillons" right: an ordinary Gmail draft, marked
"préparé par <agent>" here, with any recipients and attachments the
agent chose: what an agent may put in a draft is set on the agent's
side, not here. **The user sends; no tool can.**

| Scenario | What this sprint gives it |
|---|---|
| S16 | One draft on the server however many saves; the phone's edit taken or, when both changed, a sheet that keeps either or both; every version kept here |
| S17 | A reply's draft kept with its conversation ("brouillon en cours"), reopened where it was left |
| S18 | No completion in the text; recipients suggested from people the account wrote to |
| S19 | Reply-all with recipients resolved by the rules (CONT-02–04), the quote folded, threading headers right for Gmail and Outlook, a PDF attached |
| S20 | The hold with Annuler, the outbox's states in place, the uncertain send settled by Envoyés, never twice |
| S25 | `create_draft` and `update_draft` through MCP, with attachments; the marker; no send |
| S34 | "Nouveau message" everywhere and on `c`, from the current account, saved as a draft, Brouillons, Supprimer with its undo |

## 1. Programs and crates

| Crate | In Sprint 7 |
|---|---|
| `owl-compose` | **New**, no I/O: a message built from a draft (headers, encodings, MIME), replies' recipients, subjects, threading headers and quotes |
| `owl-sanitize` | **New**, taken out of `owl-reader`: the sanitizer (ammonia's lists, the CSS step) the reader and a reply's HTML quote both go through, without Blitz or the reader's client |
| `owl-smtp` | **New**: the SMTP connection (lettre's), its steps driven one by one, and its wire guard |
| `owl-types` | Drafts, the outbox's states; `DiscardDraft` as a user-only kind; still no kind that sends |
| `owl-store` | Migration 0009: drafts, their versions and attachments, the outbox; drafts kept out of conversations' messages |
| `owl-imap` | The gesture session gains `append` to Drafts (and to Sent on a plain server) and its guard's forms (section 12) |
| `owl-sync` | The sender uploads, replaces and discards drafts; **the outbox's sender** submits through `owl-smtp` and settles the sent copy |
| `owl-link`, `owl-daemon` | The drafts' and the outbox's requests and events; `send` refused on any connection but the window's |
| `owl-mcp` | `create_draft`, `update_draft`; `read_conversation` shows drafts apart |
| `owl-window` | The composer and its kit, Brouillons, Boîte d'envoi, the outbox's bar, replies' entry points, the conflict sheet, `mailto:` |
| `owl-words`, `owl-config` | The new words; per account `display-name`, `signature`, `smtp` |
| `owl-bench` | An SMTP responder of ours; the Gmail layer learns drafts (APPEND, `\Draft`, `X-GM-RAW "rfc822msgid:"`) and files submitted mail in Sent |

`owl-compose` knows no store, no socket, no IMAP: it turns a draft
(fields, text, quote, attachments' bytes) into exact bytes, and a
message being answered into a reply's fields. `owl-smtp` knows no
store. Only the daemon writes; the window and the MCP server ask.

## 2. The composer

**Where.** In the reader's column, as the mockup draws it: a reply
under its conversation, in place of "Répondre à <prénom>… `r`"; a new
message alone, headed "Nouveau message · <compte>". One composer open at
a time in the window; opening another closes the first (its draft
kept). Under 860 px the composer fills the window, with a back button.

**Its lines**, top to bottom:

- **De**: the account's display name and address, then "part seulement
  de <compte>". Not a picker: the sending account is the draft's for
  its whole life (CONT-01, SYNC-24). A new message is the current
  account's; to write from another, switch account first.
- **À**, **Cc**, and **Cci** (shown by "Cc Cci" at the line's end, or
  when a draft has some): recipients as `Chip`s (initials on the name's
  colour, the name, the address on hover, ✕ to remove), then a field.
  A typed or pasted address becomes a chip on `,`, `;`, Enter or
  leaving the field; a paste of several addresses (`Nom <a@b>, c@d`)
  becomes several chips; an address that does not parse stays red,
  "adresse incomplète", and blocks Envoyer.
- **Suggestions** (CONT-57), under the field from the second letter
  typed: up to six people **this account** wrote to (To counts 1, Cc
  0.5), or who wrote to it and were answered, ranked by those mails
  with the older ones counting less (a year halves their weight); never
  an address only received from, a list's address, a "via" name, a
  `noreply`, nor one from a mail flagged by CONT-15. Each shows its name
  and address; ↑ ↓ and Enter, or a click, make it a chip. Nothing is
  suggested in the text (S18): this list is facts the copy holds, not a
  guess.
- **Objet**: a reply's is "Re: " and the original's subject with its
  run of prefixes stripped (CONT-32, CONT-50's list, which `owl-sync`'s
  threading already holds as data); a forward's "Fwd: ". Editing a
  reply's subject shows one line under it: "Gmail en fera une nouvelle
  conversation" (a Gmail account; CONT-32).
- **The text**: iced's `text_editor` (spike 2), the account's colour
  for the caret, Literata like plain mail. **No suggestion while
  typing** (S18, decided). Its **undo and redo** are ours (spike 2:
  iced has none): Ctrl+Z and Ctrl+Shift+Z over an edit history, grouped
  by word, 500 steps, kept while the composer is open. Paste is plain
  text (spike 2). Ctrl+Enter sends. Keys typed here never reach the
  window's own (`z`, `e`…).
- **The signature**: the account's (its settings' "Signature", plain
  text, one per account; a signature with an image or HTML comes in
  Sprint 10, [#102](https://github.com/mattboll/hocus-owl/issues/102)), under the
  text, after "-- ", in the editor (so it can be changed for one mail),
  never inserted twice when a draft is reopened (CONT-36).
- **The quote**, for a reply or a forward: one folded line, "Le jeu. 26
  nov., Gérard Lenoir a écrit…" (the mockup's), which unfolds to the
  quoted text, read only. A forward's line is "Message transféré de
  <nom>, jeu. 26 nov.". It is not in the editor: it is built into the
  message at sending (section 5).
- **Attachments**: `Attachment` cards (Sprint 5's), name cut in the
  middle (CONT-23), size, ✕. A forward starts with the original's.
- **The foot**: where the draft is ("Enregistré ici, 8:52",
  "Enregistré sur Gmail, 8:52", "Gardé ici ; ira sur Gmail au retour du
  réseau", or "…après la reconnexion"); **Joindre** (the desktop's file
  chooser, through the portal; a file dropped on the composer too);
  **Supprimer**; **Fermer** (the draft stays: in its conversation, or in
  Brouillons); **Envoyer** with `Ctrl ↵`. Envoyer is off while there is
  no recipient or an incomplete address, and says why on hover.

**The editor is plain text** (confirmed; rich text in the mails
written comes in Sprint 10, [#104](https://github.com/mattboll/hocus-owl/issues/104)): iced has no rich
text editor (spike 2), and a mail client's own does not exist in Rust.
What the user types is sent as he typed it, with a generated HTML twin
(section 5) so that Gmail and Outlook show it as a normal mail and fold
the quote.

**Reopening a draft** (a row's "brouillon en cours", Brouillons, `r` on
a conversation holding one) restores fields, text, attachments and the
caret's place; the editor's undo starts afresh. (As built: the window
keeps each draft's caret while it runs; a draft it did not close itself
reopens with the caret at its text's end.)

**`mailto:` links** in the reader (Sprint 5 left them for now) open a
new message from the current account with `to`, `cc`, `subject` and
`body` only: never `attach`, `from`, `bcc` or other headers (CONT-14).
Being the desktop's handler for `mailto:` comes with the package
(Sprint 8: [daily-use](daily-use.md) section 6, which builds both).

As built (MVP, 2026-11-24; ticket 10, `owl-window`'s `composer/` and the
kit's `ui::composer`, `ui::recipient_field`, `ui::history`, `ui::tip`):

- Not built (the MVP cut): Subject's "Gmail en fera une nouvelle
  conversation". Built in Sprint 10 (#150): the attachment-word check,
  a dropped file, the lines that say why a recipient is there (below);
  (#116) the suggestions.
- **Suggestions** (#116; CONT-57): `owl-store`'s `Reader::correspondents`
  reads, once a composer opens, everyone the account's address wrote to
  (To 1, Cc 0.5) or who wrote and was answered in the same conversation
  (1), each mail halved a year; never the account itself, a `noreply`,
  an address with a "via" name, one that only ever sent automated mail
  (a list's, a newsletter's), nor a suspect mail's sender. The list is
  the kit's popover card hanging under the field (`ui::anchored`): each
  person's name, the address at its right; the first is chosen unless
  what is typed is an address already; ↑ ↓ move, Enter or a press takes
  one; a press beside it closes it. Someone already a recipient is not
  offered.
- **Why** (#150): `draft_open`'s `why`, one line each above the text on
  the mockup's `.c-left` ground (the `mailto:` line's): "Tu étais en
  copie cachée : la réponse ne va qu'à <nom>", "Réponse à l'adresse que
  <nom> a demandée (Reply-To)", "Ton adresse <adresse> est retirée de la
  réponse", and, for CONT-04's warning, "La réponse va à ton adresse
  <adresse>". Said as the draft is made, not kept: a draft opened again
  has none.
- **The attachment check** (#150; CONT-05): `owl_compose::speaks_of_attachment`
  reads the text above the last `-- ` line, quoted lines (`>`) left
  out, against both catalogues' `composer.attachment_words`. Asked
  once a draft, above the foot, with "Joindre…" and "Envoyer"; a file
  attached answers it.
- **A dropped file** (#150) is attached as a chosen one is, wherever on
  the window it falls, while a composer is open. Off Wayland, winit's
  event; on Wayland (winit 0.30 has none), the window's own
  `wl_data_device` on winit's display (`owl-window`'s `dropped`), which
  reads a drop's `text/uri-list` and keeps its local `file:` paths.
- **Opening**: `Message::Composer(composer::Msg::Open(Open::new |
  reply | reply_all | forward | draft))` (ticket 11's entry points use
  it): `draft_open`, after the composer open before is closed (its
  `draft_close` first). It shows under its conversation when the reader
  shows it, else alone in the reader's pane (headed "Nouveau message ·
  <compte>" for a new one), and fills the window under 860 px with a back
  button (Fermer). Another conversation opened closes it, its draft kept
  (the mockup's).
- **Lines**: De is the draft's `from` (the display name when the
  account has one). Cc and Cci show when they hold some, or once "Cc
  Cci" (at À's end, while one of them is hidden) is pressed. A chip is
  made by `,`, `;`, Enter, or another field of the composer taking input
  (iced tells no field's leaving); a paste is an input that grew by more
  than one character, all of it chips. The address rule is
  `owl_types::address::valid`, the one `owl-compose` checks again.
- **The text**: the editor grows with its text (no scroll inside it);
  alone, the composer scrolls above its foot. Ctrl+Z, Ctrl+Shift+Z and
  Ctrl+Y over `ui::history` (500 steps, a word and the spaces or signs
  after it one step, a paste or a deletion run another, a caret's move
  ending one). The caret is in the text's colour: iced draws both with
  one colour.
- **The quote**: "Le jeu. 26 nov., <nom> a écrit…" (a forward's
  "Message transféré de <nom>, jeu. 26 nov."), read from the message
  answered in the store; unfolded, "Le jeudi 26 novembre à 8:31, <nom> a
  écrit :" and its text, which a press folds again.
- **Files**: the mockup's pills (clip, the name cut in its middle, the
  size, ✕), not Sprint 5's cards. Joindre asks the FileChooser portal's
  `OpenFile` (several at once); each file is a `draft_attach`, a refusal
  said under the foot ("« x » n'est pas joint : …").
- **Saves**: `draft_save` at most once a second while the draft changes
  (the first at once), at once on Fermer, Échap and Envoyer; one request
  on a draft at a time, in order. The foot says "Enregistrement…" while a
  change waits for its save, then "Enregistré ici, 8:52" (drafts stay
  here); a refused save "Pas enregistré : <pourquoi>" with Réessayer.
- **Envoyer** waits (off, why on hover) for a recipient, an address
  that parses, 100 recipients at most, and a size under the server's SMTP
  `SIZE` (25 MB on Gmail) as estimated here (the files in base64, the
  text and quote twice, 4 KiB of headers; the background process builds
  the exact bytes and refuses again in words). Pressed, or Ctrl+Enter
  in the text or one of the composer's fields (Ctrl followed while it is
  open, none held at its opening): the fields made chips, the checks, `draft_save` then
  `send`; held, the composer closes (the outbox's bar is ticket 11);
  refused, "Pas parti : <pourquoi>" under the foot.
- **Supprimer**: `draft_discard`, the composer closed, the toast
  "Brouillon supprimé" whose Annuler (`z`) is the account's `undo`.
- Screen readers: the composer's group "Brouillon", its fields by their
  names (De, À, Cc, Cci, Objet, "Le message") with what they hold, each
  chip's and file's ✕, the quote (expanded or not), where the draft is,
  and Envoyer disabled with why.

## 3. Replies and forwards

**Who it goes to** (`owl-compose`, from the message answered: the
newest message of the conversation not from the user, else the newest;
the reader's per-message "Répondre" picks another):

| | To | Cc |
|---|---|---|
| **Répondre** | `Mail-Reply-To`, else `Reply-To`, else `From`; but `From` when `Reply-To` is the `List-Post` address (CONT-04). Answering the user's own sent message: its To | — |
| **Répondre à tous** | the same, plus the original's To | the original's Cc; `Mail-Followup-To` replaces both when present (CONT-04) |
| **Transférer** | empty | empty |

- **"Me" is removed** from reply-all (CONT-03): every account's
  address and the user's known aliases, `+tag` variants, case-blind,
  dots ignored for `@gmail.com` only. Another account's address is
  removed **and said**: one line under the recipients, "Ton adresse
  <perso> est retirée de la réponse". Never silently.
- **Bcc'd** (no "me" address in To or Cc of the original, CONT-02):
  "Répondre à tous" acts as "Répondre", with the line "Tu étais en
  copie cachée : la réponse ne va qu'à <nom>". It can still be widened
  by hand.
- **"Reply-To" says why** when it changed the recipient: "Réponse à
  l'adresse que <nom> a demandée (Reply-To)". The same line when To
  resolves to one of the user's addresses (CONT-04).
- **A reply to the other account's mail is impossible**: the composer
  belongs to the conversation's account (CONT-01).

**Threading** (CONT-32, SYNC-85): `In-Reply-To` is the answered
message's Message-ID; `References` is its References (or In-Reply-To)
then its Message-ID, trimmed under 998 characters keeping the first
identifier and the last two. Both are fixed when the draft is created
and kept in every version. The subject keeps "Re: " plus the original's
base subject, which Gmail needs to keep the conversation.

**Forwarding** is inline, as Gmail does: the original's visible text
quoted under a localised header block (De, Date, Objet, À), and **every
part that is not the body carried once** (CONT-35): parts its HTML
references by `cid:` stay in `multipart/related` with their Content-ID,
all others become attachments. A signed or encrypted mail is forwarded
as an attachment (`message/rfc822`). Forwarding a mail set apart for
agents is the user's own gesture: no restriction.

**As built in Sprint 7** (`owl_compose::reply` and `forward`, from the
original's bytes and its INTERNALDATE, giving a `Draft` with its text
empty; the lines that say why came in Sprint 10, #150: `Replied::why`):

- **"Me"** is `owl_compose::Me`, built from every account's address and
  alias: case-blind, the local part's `+tag` ignored on every domain,
  dots on gmail.com and googlemail.com only (`owl_types::same_identity`).
  A plain Répondre keeps an address of the user's (the window will warn,
  CONT-04); Répondre à tous removes them all, and each address comes
  once, with the first name it came with; Cc never repeats To.
- **Bcc'd** is decided only for a mail the user did not send and that
  did not come through a list (`List-Id` or `List-Post`): a list's member
  is in neither To nor Cc without being in Bcc, and reply-all keeps the
  list.
- **Reply-To is the list's** when every Reply-To address is a `mailto:`
  of `List-Post`. Answering the user's own sent message goes to its To
  only when neither `Mail-Reply-To` nor `Reply-To` names someone (CONT-04:
  "From me, To me, Reply-To client" goes to the client).
- **References** start from `owl-mime`'s list (References, then any
  In-Reply-To id it lacks), then the Message-ID once. Trimming keeps, in
  this order, the last id, the one before, the first, then the latest
  ones as long as they fit: the line `References: <…> <…>` is at most 998
  characters; an id alone over the line is dropped.
- **The subject** drops the leading run of CONT-50's prefixes (the list
  is data in `owl-types`, `src/subject/prefixes.txt`, which the copy's
  threading reads too) and keeps leading list tags after the one "Re: ":
  "[dev] Re: Bug" gives "Re: [dev] Bug". A forward's drops them too and
  takes "Fwd: ".
- **A forward's body** is Gmail's: the header block ("---------- Message
  transféré ---------", De, Date, Objet, then À when the original had a
  To; English "Forwarded message", From, Date, Subject, To), then the
  original as it was, without `> ` in the text and without a blockquote
  in the HTML (the header in `div.gmail_attr`, the original after it in
  `div.gmail_quote`). Its HTML goes through the same sanitizer as a
  reply's quote. A nested message is carried as `<Subject>.eml`; a
  signed or encrypted mail (`multipart/signed`, `multipart/encrypted`,
  `application/pkcs7-mime`) goes whole as `<Subject>.eml`, without a
  quote. Parts keep their names as the reader reads them (CONT-22); one
  without a name stays without.
- The remote images of the original become their `alt` text in the
  quote, loaded in the reader or not (section 12's `draft_open`); the
  window picks the message answered.

## 4. Drafts

### Here first

The window sends the whole draft (fields, text, attachments' ids) to
the background process **at most once a second while it changes, and
at once on Fermer, on switching away and on Envoyer** (`draft_save`).
The daemon writes it in the account's store, in the writer's
transaction: **a crash of the window loses at most a second of typing;
a crash of the daemon, nothing committed** (needs §6.2). The draft's
text is limited to 512 KiB (the link's lines stop at 1 MiB): beyond,
the composer says "Trop long pour un mail : 512 Ko de texte au plus".

**An empty draft is never kept** (#234, #274), whether or not something
was typed in it: it is not uploaded, and when its composer closes it ends
here: no draft is left, in Brouillons, on its conversation or on the server
(an empty reply beside the one written elsewhere is the duplicate this
removes). **Empty is about what the user put**, not about what the opening
put. Opening the composer makes the draft with a reply's recipients and
subject, its quote, a forward's files, a `mailto:` link's fields; the store
keeps them beside the draft as its opening's (migration 0022: the fields
in `drafts.opening_*`, the files marked in `draft_attachments.opening`).
A draft is empty when all of this holds:

- every recipient (À, Cc, Cci) is one the opening put;
- the subject is blank, or still as the opening put it;
- the text is blank (nothing but spaces and line breaks), or still as the
  opening put it;
- every file on it is the opening's.

So a draft opened and never changed is empty, and so is one typed in then
erased, a reply back to its opening state, and a reply or a forward from
which the user only took something off (a recipient, the quote, a file).
What he added or rewrote is his: one recipient more, another subject, a
quote cut short. De, the signature left out and the format are not read.

**If a version of an empty draft already reached the server** (typed,
uploaded, then erased), the closing takes it to the Trash as a discarded
draft's goes (below, "Discarding"): its uploads still waiting are
cancelled, and a `discard_draft` record of the user's is written, waiting
at once, before anything is sent; `UID MOVE`, never `\Deleted` nor
`EXPUNGE`. Annuler does not pick it (the user did not ask it; the version
is in the Trash). Without anything on the server, nor an upload on its
way, no record is written.

**Not concerned** (`drafts.at_close` says which, `stays`): a draft an
agent wrote, even empty, even after the user edited it; and a draft the
user asked to send or to discard: Envoyer and Supprimer are his, and a
send cancelled or a discard undone brings back a draft that stays,
whatever it holds. A draft written before migration 0022 follows the rule
from then on; where its opening is not known (the user had changed it),
only a blank field is empty.

**A draft is open for its composer's life, no longer** (#238): from
`draft_open` to `draft_close`, a send or a discard. A window that dies
(killed, crashed, its link cut) says none of them, so the daemon keeps, in
memory, which connection's composer is on which draft, and **when a
connection ends, closes the drafts it held as `draft_close` does**: an
empty one ends, the others are kept and go to the server as any closed
draft. A draft another connection's composer is on stays open. A
store that opens has no composer on any draft: the drafts a run before
left open (the daemon killed with a composer open) are closed the same
way as it opens, before any client is answered.

**Nothing typed is lost to that closing.** A window may outlive what
closed its draft (its link cut and back, the daemon started again under
it, not for an upgrade, which closes first): its composer is still on the
draft. Two things hold it, either enough alone:

- **The window takes its draft back when its link is back**: `draft_open`
  with the draft named, before any other request of it, then a save of
  what was typed meanwhile. The draft is open again and that connection's;
  what the composer holds stays, the answer's fields are not read.
- **A draft that ended empty comes back for the composer still on it**
  (`at_close` is `ended` for it alone): opened again, it is open and
  empty as it was; saved (a save that came first), it is open with what
  the save holds, kept and due as any draft that is not empty. The record
  that takes its version to the Trash is cancelled if it still waits, and
  the version stays the draft's; gone or on its way, the version is in the
  Trash and the draft's next upload is a new draft. A draft the user
  discarded is never brought back so.

A connection that saves an open draft holds it as one that opened it: the
draft is closed with that connection too.

**Attachments** go through the daemon too: the window passes the
file's path (the portal's document path), the daemon copies its bytes
into the store as a blob at once (rule 1 of foundations, hashed), so the
draft keeps it if the file moves or changes. The name is kept as shown
(CONT-22, CONT-23); the type from the name's extension, else
`application/octet-stream`.

### On the server

**When** (confirmed): **30 seconds after the last change,
and when the composer closes**, never at every keystroke (SYNC-12,
CONT-37); an empty draft is not uploaded (above), whatever was typed in
it before. A draft whose message exceeds 1 MB (attachments, mostly)
goes only when the composer closes and at most every 10 minutes while
it is open: IMAP sends the whole message each time, and Gmail allows
500 MB of upload a day (SYNC-50). Uploads of the day are counted from
the versions the server took, each from its APPEND's answer, whether or
not the server then said where it is (#237); past 300 MB in 24 hours,
drafts wait here, said in the foot ("Gardé ici ; ira sur Gmail demain").

**How, on Gmail** (spike 7, decision 0002), each upload is one journal
record (`save_draft`, the user's or the agent's, not undoable: the
editor has its own undo), with steps committed one by one (SYNC-06):

1. **Build** the version: the draft's bytes from `owl-compose`, with
   **a new Message-ID for this version**, `<128 random bits@the From
   domain>` (never the hostname, CONT-39), recorded first as the
   record's upload marker (SYNC-14). A reply's version carries the
   thread's `In-Reply-To` and `References`; a new message's carries
   `References: <the previous version's Message-ID>`, so every version
   stays in one Gmail conversation (spike 7, case A). `Date` is the
   save's; the send sets its own (CONT-39).
2. **Check the base** (below): the version this one replaces must
   still be the server's.
3. **APPEND** it to the `\Drafts` mailbox, flags `(\Draft \Seen)`;
   `APPENDUID` gives its UID; its `X-GM-MSGID` is fetched by that UID.
4. **Move the previous version** (`UID MOVE` from `\Drafts`) **to
   `\Trash`**: never `\Deleted` + `EXPUNGE`, which Gmail leaves in
   place (spike 7). The previous one goes **after** the new one is
   confirmed (SYNC-04: never the source before the destination).

**What proves a message ours** (#279): its Message-ID and its size, both,
say a message of Drafts a copy of a version built here (what the copy
links a version by, below). **One proof, for every path**: the version an
upload finds already in Drafts (by its marker, or read before its
APPEND), its extra copies, and the copies that leave at an upload, at
Supprimer and at a send's end. The Message-ID alone proves nothing: a
message under one of ours with another size (another client rewrote it)
is neither taken for the version appended nor moved as a copy of it; the
version, not found, is appended (again, where its copy is gone).

**An APPEND whose answer was lost** (a cut before the tagged answer;
SYNC-14) leaves the record `checking`: at the next connection, `UID
SEARCH X-GM-RAW "rfc822msgid:<marker>"` (Gmail; elsewhere `UID SEARCH
HEADER Message-ID <marker>` in Drafts) finds it once (done), never (sent
again: one attempt more), or twice (the extra one moved to `\Trash`).
The search goes by the Message-ID alone: each message it finds is read,
and counts only with the version's size too (above). Never a second
APPEND while the first may be in flight. A record left `checking` whose
draft ended meanwhile (sent, discarded) still looks for its copy, which
goes to `\Trash` (#236). One whose draft is being sent, or waits for an
answer (a conflict, gone elsewhere), moves nothing: the send's end,
Supprimer or the next upload finds its copy.

**An APPEND answered without its id** (#237: no `APPENDUID` and nothing
under the marker yet, or Gmail not saying the version's `X-GM-MSGID`)
leaves the record `checking` as well, never refused: the server holds the
version, and a refused record would leave its draft due again, appended
once more at each pass. The next connection finds it by its marker, as
above. Three such rounds end the record, as any other (SYNC-14); the copy
left then leaves Drafts with the next upload (below).

**No stray copy of ours** (#236): at each upload, at Supprimer and at a
send's end, every message of Drafts that is a version of the draft, but
the one kept, is moved to `\Trash`. A version is found where the store
knows it on the server, and, built here, wherever a message of Drafts is
proved a copy of it (above): a copy the store never knew, its APPEND's
answer lost and its record ended since, leaves too. A message under one
of our Message-IDs with another size is not provably ours, and a version
taken from elsewhere is known by its place only: neither is touched on
that account. A send's end and Supprimer leave their record, for the
sender to look, whenever a version built here went and was never
confirmed.

**On a plain server** the same, with its `\Drafts` and `\Trash`
mailboxes (special-use flags only; SYNC-80, CONT-46). A server without
an announced `\Drafts` or `\Trash`, or without UIDPLUS, keeps drafts
**here only**, and the account's settings say so ("Les brouillons
restent sur cet ordinateur : <serveur> n'a pas de dossier Brouillons
annoncé"): hocus-owl creates no mailbox for them and never expunges a
version.

**A place is a mailbox, its UIDVALIDITY and a UID, all three** (#273,
SYNC-02). The store keeps where a version is on a plain server with the
UIDVALIDITY it was read under, and a version is found by its place only
in Drafts read under that same UIDVALIDITY, by that same name. Once the
server has rebuilt Drafts (a migration, the mailbox removed and made
again), the UID a version had is any message's, and that message is never
moved in the version's stead. A place read under another UIDVALIDITY, or
none, **says nothing**: no message is moved on its account, and the base
is neither there nor gone: the draft is never said "supprimé ou envoyé
ailleurs" for it, the base's reading before a send lets the send go, and
the next upload goes as a first one does (a draft written elsewhere in
its conversation is still read, as beside it). A version built here is
still found, wherever it is now, by its Message-ID and size (above), and
leaves as any other; one taken from elsewhere, known by its place only,
stays in Drafts. On Gmail a version is known by its `X-GM-MSGID`, which
no renumbering changes.

**Old versions in the Trash** (confirmed): Gmail keeps each replaced
version in its Trash for 30 days, then purges it. hocus-owl never
empties the Trash nor deletes from it (needs §6.3): it deletes nothing
on the server.

**Over quota** (`[OVERQUOTA]`, SYNC-95) or over `APPENDLIMIT`: the
draft stays here, and the foot says why ("Gardé ici : <Gmail> est
plein"). It goes once there is room.

### The base: the phone and the laptop (S16, SYNC-13, CONT-37)

Each draft records **its base**: the server version it was last in step
with (`X-GM-MSGID` on Gmail; mailbox, UIDVALIDITY and UID elsewhere),
and whether it **changed here since**. Before every upload and every
send, the sender reads the base:

| On the server | Changed here since? | What happens |
|---|---|---|
| the base, unchanged, alone in its conversation | — | upload (or send) as above |
| the base (or none yet: a first upload), and beside it **a draft written elsewhere**: a `\Draft` in the same conversation, not one of ours | nothing written here: ours is still as it was opened, as an empty draft is (above, "An empty draft is never kept"; #283) | **ours yields** (#235): its versions are moved to `\Trash`, the other becomes the draft as a successor does; nothing uploaded, the other never touched |
| the same | something written here | **nothing is uploaded**; the conflict sheet asks (below) |
| gone, and a **successor**: a `\Draft` in the same conversation (`X-GM-THRID`; elsewhere the same `In-Reply-To`, or for a new message the same `References` root), newer, not one of ours | no | **the successor becomes the draft**: its text and fields replace ours, here and in an open composer ("Repris tel que modifié ailleurs, 8:49"); nothing uploaded |
| the same | yes | **nothing is uploaded or sent**; the conflict sheet asks (below) |
| gone, no successor | — | nothing is uploaded or sent; the composer and the row say "Ce brouillon a été supprimé ou envoyé ailleurs", with "Le garder en brouillon" (a new upload) and "Le laisser" (the draft ends here; its versions stay in the store) |

**The conflict sheet** (the mockup's): "Ce brouillon a aussi changé
ailleurs", the two texts side by side, "Sur cet ordinateur" and
"Ailleurs", each with its time and word count, the differences marked;
**Garder celle-ci** (ours is uploaded, the other moved to `\Trash`),
**Garder l'autre version** (it becomes the draft; ours stays among the
versions), **Garder les deux** (ours is uploaded as a second draft with
a new Message-ID, the other kept). Nothing is sent or overwritten
before a choice. Flags and labels the other version carried (a star)
are carried to the kept one (SYNC-13).

**A draft written elsewhere beside ours** (#235; the table's second and
third rows). Without the rule both stay, here and on Gmail: an empty reply
of ours beside the one written on the phone. **Nothing written** has one
meaning, the one of "An empty draft is never kept" (#283): a reply with
only its recipients, its subject and its quote, a forward with only its
own files, a draft typed in then brought back to its opening state, yields
in silence as an empty new message does; the conflict sheet opens only
when something of the user's was written since the opening. "Not one of
ours" is a version of none of our drafts, which the store knows by its
Message-ID: two drafts of ours in one conversation stay two, and neither
is the other's successor. It is read where the base is: by an upload's record.
So that a draft in step, closed or open, is read too, the copy bringing a
draft written elsewhere into the conversation of a draft of ours on the
server makes ours due at once, once (`drafts.beside_read`, migration
0020): its record reads Drafts and appends nothing, whatever it finds:
should the other draft be gone before it is sent, ours is there,
unchanged, and stays the base (#283). The minute's reading of an open
draft and the check before a send leave it to that record:
they move nothing, and a send goes. Yielding, ours goes to the Trash
**before** the store takes the other, so that a record cut there and sent
again finds ours gone and a successor, never ours to append in its place.
When the conflict is answered "Garder l'autre version", ours is still in
Drafts: it goes to the Trash with the draft's next upload, its send or
Supprimer.

**The record that read the base ends with what it found** (#272). A
successor taken (in the place of ours, or beside ours yielding), the
conflict raised, the draft found gone: the store keeps it and ends the
upload's record in **one write**. Were the record ended in a write of its
own, a stop between the two would leave it to be sent again at the next
start, when the version taken is one of ours and the base: the record's
own, older version would be appended in its place and the one taken moved
to the Trash; the same over the version the user chose, a conflict
answered "Garder l'autre version" before that start. A stop before that
write changes nothing in the store: the record reads the base again, and
decides again.

The phone's identity rules are what spike 7 saw on Gmail's web page (a
new `X-GM-MSGID`, the same `X-GM-THRID`); the phone app's own offline
drafts are checked on the test account first (section 14) [?: does the
app keep the conversation, and the Message-ID].

**Versions**: every version uploaded, and every successor taken from
elsewhere, stays in the store (absence is never deletion), which is
what lets "Garder l'autre version" and "Garder celle-ci" lose nothing.
**No versions panel in Sprint 7** (confirmed): two texts show side by
side only in the conflict sheet, when both devices changed the draft.

### Drafts and the copy

The sync already copies `\All` on Gmail and every mailbox elsewhere:
**our versions come back** through it. The store links each to its
draft by Message-ID (unique per version) and size, so a version is
never shown as a message of its own. **Drafts are kept out of
conversations' messages** (counts, snippets, unread, newest date,
search results but `in:drafts`, MCP's `messages`): a conversation shows
its draft as its row's chip and the reader's line, not as mail. A
`\Draft` message that is not ours (written on the phone, on the web)
is a draft too, "écrit ailleurs", which the user can open: editing it
makes it ours, with it as base.

### Discarding

**Supprimer** (in the composer; a draft's row in Brouillons) is a
journal record of kind `discard_draft`, **the user's only** (an agent's
record cannot hold it, as Sprint 6 made `trash`): every version of the
draft on the server is moved to `\Trash` (`UID MOVE`), the draft ends
here. Its toast: "Brouillon supprimé", with Annuler (`z`), 10 seconds
like every toast, and later by `z` as any record (triage.md, section
5). Undone **before it was sent**, it is cancelled; **after**, the
draft comes back here and its last version is uploaded again as a new
draft (the copy in the Trash stays there): nothing depends on what
Gmail does with a mail moved out of its Trash. This is the deletion
needs §6.3 allows, in its gentlest form: nothing is deleted for good.

As built (Sprint 10, #110, #186, #152): as above, on Gmail and on a
server with MOVE, UIDPLUS, `\Drafts` and `\Trash` (any other keeps its
drafts here); never `EXPUNGE` nor `\Deleted`. A send reads its draft's
base in Drafts before SMTP, on the account's own session: changed
elsewhere, the entry is cancelled and the draft is back here, marked as
changed. An open draft unchanged here has its base read every minute
(the phone's version taken, or the draft said gone); a closed draft is
read at its next upload only. The star and Gmail's labels (the user's
own) of the versions moved to the Trash are added to the one kept, never
taken. Tried on the Gmail test account (`gmail::drafts::`): a formatted
version read back, a label carried, the conflict raised by the phone's
version and answered, Supprimer.

## 5. The message sent

`owl-compose` builds it with **mail-builder** (Apache-2.0 OR MIT), our
headers set by hand where the brick's defaults are wrong (CONT-39):

- **From**: the account's display name and address. **Display name**:
  the account's `display-name` setting; empty, the name on the
  account's most recent sent mail (a fact the copy holds); none, the
  address alone. **No aliases** (confirmed): From is always the
  account's own address; Gmail's "Envoyer en tant que" aliases need the
  Gmail API, which GOA's token does not open (spike 7), so an alias
  sends from Gmail's page until Sprint 10 ([#103](https://github.com/mattboll/hocus-owl/issues/103)).
- **To, Cc**; **no `Bcc:` field ever**: Bcc recipients are in the
  envelope only (CONT-02). The store's outbox keeps them, and the
  reader shows "Cci : …" on the user's own sent mail from it.
- **Message-ID**: a new one when the draft enters the outbox, `<128
  random bits@the From domain>`, **kept for good**: every retry,
  "Renvoyer" included, sends the same bytes (SYNC-20, SYNC-21).
- **Date**: when it enters the outbox, with the computer's offset
  (CONT-39: `+0100` in Paris in November). The `Date` is taken before
  the hold so that a retry sends the same bytes.
- **Subject** and names in RFC 2047 encoded words; **attachments** with
  both `filename*=UTF-8''…` and `name="=?UTF-8?B?…?="` (Outlook,
  CONT-39); bodies only in quoted-printable or base64, never 8-bit;
  every line at most 78 characters (base64 76).
- **No** `User-Agent`, `X-Mailer`, hostname, or our draft's marker:
  nothing that tells two accounts are one person (CONT-39).
- **The body** (confirmed: plain text, its HTML made at sending):
  `multipart/alternative`:
  - `text/plain; charset=utf-8`, quoted-printable, **as typed, not
    hard-wrapped** (quoted-printable's soft breaks keep lines under 78
    without breaking paragraphs on a phone; CONT-40's open question
    settled this way); the quote with `> ` per depth under its
    attribution line; the signature after `-- `.
  - `text/html`: generated from the same text: paragraphs, line
    breaks, `http(s)` addresses as links, nothing else; the quote as
    Gmail's markup (`div.gmail_quote` with its attribution, then
    `blockquote.gmail_quote` with `type="cite"`; CONT-33), so Gmail and
    Outlook fold it. An HTML original is quoted through the reader's
    sanitizer, minus `<style>`, `position`, offsets, `z-index`, body
    colours, `<link>` and resource hints; remote images stay as their
    URL only if the user loaded them in the reader, else they become
    their `alt` text (CONT-33, CONT-34). The composer fetches nothing.
  - then `multipart/mixed` around it with the attachments, and
    `multipart/related` for a forward's `cid:` parts (CONT-35).
- **Attribution** in the account's language (the session's, as the
  window's words): "Le jeu. 26 nov. 2026 à 08:31, Gérard Lenoir
  <gerard@…> a écrit :" / "On Thu, 26 Nov 2026 at 08:31, … wrote:".

**Checked before it may go** (refused in the composer, in words, never
after the hold): at least one recipient, every address parsed (in
Sprint 7, an address with non-ASCII characters or a quoted local part
is refused rather than written wrong: it would need SMTPUTF8); at most
100 recipients (Gmail's limit, SYNC-23); the message's size under the
server's SMTP `SIZE` (Gmail: 25 MB with encoding, CONT-27, SYNC-95):
"Trop lourd pour <Gmail> : 31 Mo, 25 au plus. Retire une pièce jointe."
No Drive link is offered: hocus-owl has no Drive.

**The attachment check** (confirmed; CONT-05): when **the new text**
(not the quote, not the signature) holds one of a fixed list of words,
as whole words, case and accents ignored ("PJ", "en PJ", "ci-joint",
"ci-jointe", "ci-joints", "ci-jointes", "pièce jointe", "pièces
jointes", "en annexe", "joint", "attached", "attachment") and nothing
is attached, Envoyer asks once: "Tu parles d'une pièce jointe, il n'y
en a pas. Envoyer quand même ?" with "Joindre…" and "Envoyer". The list
is data, in both catalogues' language files; no meaning is guessed.

## 6. Sending (S20)

### The outbox

**Envoyer** sends `send {account, draft}` on the window's connection.
The background process, in one transaction (SYNC-21): saves the draft,
**builds the exact bytes** (section 5), writes the **outbox record**
(the bytes as a blob, the envelope: the From address and every
recipient, Bcc included), and marks the draft `sending`. The composer
closes; a second click finds nothing to send.

**Who may send**: only a `send` request on a connection whose hello said
`window`. The MCP server and the CLI have no `send`; the daemon refuses
it from them (`not_allowed`), and **no gesture kind sends** (Sprint 2):
an agent's record cannot become a send, by the types. Every SMTP
submission names one outbox record in `submitting`, made by such a
request (section 12, the SMTP guard).

**The outbox's states** (an enum, persisted at every change; SYNC-20,
SYNC-23):

```
held ──(the delay ends)──► queued ──► submitting ──► accepted ──► sent
  │                          ▲  │           │  │
  └─► cancelled (Annuler)    │  │           │  └─► rejected (5xx)
                             │  │           └────► unknown ──► checking ──► sent
     deferred (4xx, no net) ─┘  └─► cancelled (Garder en brouillon)   └─► not_found
```

- **held**: the undo delay (confirmed: 10 seconds, as every toast), counted
  on the monotonic clock. "Annuler" in the bar, or `z`, cancels it: the
  draft comes back in its composer, nothing reached a server. A daemon
  restarted during the hold holds it again from the start: the user's
  gesture stands, and he still has his delay.
- **queued**: ready, waiting for the network or the account (offline,
  signed out). It goes by itself, once, when they are back.
- **submitting**: the SMTP session runs (below).
- **accepted**: the server said `250` to the message's final dot. Sent
  for sure; what remains is the copy in Envoyés (SYNC-22).
- **sent**: the copy is found in Envoyés (Gmail), or appended (plain
  server). The draft's versions then go to `\Trash` (SYNC-12, the
  same record kind as Supprimer, of origin `send`, not undoable).
- **deferred**: a temporary refusal (4xx), or the connection lost
  **before the message's final dot**: the server certainly did not
  take it, so it is sent again with the account's backoff (2 s doubling
  to 5 minutes), alone (one message never blocks another, SYNC-23); after
  24 hours, `rejected`.
- **rejected**: a permanent refusal (5xx), with the server's words.
- **unknown**: the connection lost (or 10 minutes without an answer,
  RFC 5321's limit for the final dot) **after the final dot was
  sent**: the server may have it. **Never sent again by itself**
  (principle 7).
- **checking** (Gmail): every 30 seconds for 5 minutes, `UID SEARCH
  X-GM-RAW "rfc822msgid:<its Message-ID>"` in `\All` [?: checked on
  the test account]: found, `sent`; not found after 5 minutes,
  `not_found`. **On a plain server** nothing can be checked (it keeps
  no copy of what it sends): `unknown` asks the user at once.
- **not_found**, **unknown** on a plain server, **rejected**: the user
  chooses: **Renvoyer** (the same entry, the same bytes and Message-ID,
  back to `queued`) or **Garder en brouillon** (`cancelled`, the draft
  back in Brouillons). A `rejected` message offers **Rouvrir en
  brouillon** instead of Renvoyer, to change what the server refused.
- **At start**, a record found `submitting` becomes `unknown`, never
  `queued` (SYNC-20).

As built (MVP, 2026-11-23: Gmail only, no draft on the server; since
Sprint 10, drafts go to the server as section 4's as-built note says, and
a send first reads its draft's base there):

- The sender runs for Gmail accounts only, beside the account's runner;
  its SMTP session is its own, one per message, but it looks in All Mail
  on *work*'s connection, between two of its steps (SYNC-51).
- The hold counts from when the sender first sees the entry, on the
  monotonic clock; again from the start after a restart.
- The entry is `submitting` once the session is signed in: no network, or
  a sign-in refused, leaves it `queued`. A refused sign-in gets one new
  token; refused again, the account needs signing in again (S4) and the
  entry waits.
- A refusal at `MAIL`, any `RCPT` or `DATA` stops the whole message: it
  goes to all its recipients or to none (5xx `rejected`, 4xx `deferred`).
- `deferred`'s 24 hours count on the monotonic clock from the first
  deferral this run sees.
- `accepted` and `checking` are both looked for (at once, then every 30
  seconds); the catch-up storing the copy settles them too. `not_found`
  comes from a look that ran after the 5 minutes; a look that could not
  run counts nothing. Sent, the entry's copy is `found`.
- Sent, the draft is `sent` and nothing else happens: its versions are
  here only (no record of origin `send`, no `\Trash`).
- A stop cuts a session in flight: at the sender's next start, an entry
  left `submitting` is `unknown`.
- A line the SMTP guard refuses: the entry `rejected` ("hocus-owl
  refused to send it: a bug of hocus-owl"), the account in `error` as
  for IMAP's guard.

### The SMTP session (`owl-smtp`)

- **Where**: the account's submission server: Gmail's
  `smtp.gmail.com:465` (implicit TLS); a plain account's `smtp` setting,
  found when first needed (its IMAP host with `imap.` turned to
  `smtp.`, port 465, then 587 with STARTTLS required) and shown in its
  settings. **Never without TLS**; a certificate refused is a state of
  the account in words, as Sprint 3's.
- **Sign-in**: the account's (decision 0006): `AUTH XOAUTH2` with GOA's
  token (spike 12: accepted by Gmail's SMTP), else `AUTH PLAIN` with the
  app password. A refusal is the account's sign-in state (S4): the
  outbox waits `queued`.
- **lettre 0.11**'s `AsyncSmtpConnection` over our own stream
  (`connect_with_transport`), so the guard reads every line and the
  bench's proxy can sit in between; **its steps driven one by one**
  (`command` for `MAIL FROM`, each `RCPT TO`, `DATA`; `message` for the
  bytes), so the sender knows which step a failure follows. lettre's
  own `send` and message builder are not used.
- **One message per session**, opened when an entry is `queued`, closed
  by `QUIT`. One sender per account (SYNC-21), on the account's
  runner; accounts never wait on each other (principle 9).
- **Gmail's daily limit** (500 a day, 2,000 on Workspace, SYNC-23)
  shows as Gmail's refusal (`rejected` with its words); hocus-owl does
  not count for it.

### The copy in Envoyés (SYNC-11, SYNC-22, CONT-38)

- **Gmail files it itself** (`ServerSaves`): **never an APPEND**; the
  copy is found by its Message-ID (the catch-up, or the search above).
  Bcc kept in it or not is Gmail's [?: checked on the test account];
  ours is in the outbox record.
- **A plain server** (`ClientSaves`): after `accepted`, a separate
  record APPENDs the exact bytes sent, **plus its `Bcc:` field**, to
  `\Sent` with `(\Seen)`; marker and checks as a draft's upload. A
  failure there never makes the mail "not sent": the bar says "Envoyé ;
  copie dans Envoyés pas encore faite", and it is retried (SYNC-22). A
  server without `\Sent` gets no copy, said in its settings.
- **Detected, not asked**: a plain server that also files its own copy
  shows two messages with the Message-ID in `\Sent` after the first
  send; the account then becomes `ServerSaves` (kept in `meta`), and
  the extra copy is left where it is (never deleted).

### In the window

- **The outbox's bar** (the mockup's, at the bottom of the window, over
  the list): "Part dans 10 s" with the countdown and **Annuler `z`**
  (held); "Envoi en cours…" (submitting); "En attente d'envoi : pas de
  réseau" or "…: <Travail> doit être reconnecté", with **Le garder en
  brouillon** (queued, deferred); "Envoi incertain : vérification dans
  Envoyés…" (unknown, checking); "Pas trouvé dans Envoyés : il n'est
  sans doute pas parti", with **Renvoyer** and **Garder en brouillon**;
  "Pas parti : <Gmail> a refusé : <ses mots>", with **Rouvrir en
  brouillon**; "Envoyé à 8:53" for 6 seconds (sent). One bar per
  message, the newest on top, at most three.
- **In the conversation**: until its copy arrives, the reply shows as
  the mockup's "Ta réponse · <état>" line under the last message (the
  store with the outbox applied, foundations' rule 9); then it is the
  server's message.
- **Boîte d'envoi** appears in the sidebar, between Brouillons and
  Envoyés, **only while something waits** (queued, deferred, unknown,
  checking, not found, rejected), with its count in the warning colour;
  its rows say each one's state with the same words and actions.
- The account's banners (Sprint 6's) count drafts and sends waiting:
  "1 brouillon et 2 gestes attendent ici, et partiront après la
  reconnexion" (the mockup's).
- A send stuck while the window is closed is said by a notification in
  Sprint 8 ([daily-use](daily-use.md) section 5); in Sprint 7 the window says it when opened.

As built (ticket 11, MVP):

- Each bar's second line names the message, "à <qui> · <objet>", in
  every state (not the mockup's explaining sentences: no filler).
  `submitting` and `accepted` both say "Envoi en cours…". `queued` and
  `deferred` say "…: pas de réseau" while the account is offline,
  "…: <Travail> doit être reconnecté" while it needs signing in, else
  "En attente d'envoi".
- The countdown runs from the event's `hold_ms` (or Envoyer's answer) on
  the monotonic clock; at zero the bar says "Envoi en cours…" without
  Annuler until the next event. The window reads each account's outbox
  once at start: what is still going gets its bar (a held one counted from
  10 s again, as the sender does). "Envoyé à 8:53" goes after 6 seconds.
- Annuler and Rouvrir en brouillon bring the draft back in its composer;
  (Le) Garder en brouillon leaves it in Brouillons. `z` during a hold
  sends `outbox {cancel}` for the newest held bar (not `undo`); an
  `undo` answer naming an `entry` does the same, without a toast.
- "Ta réponse · <état>" uses the short words ("en attente d'envoi",
  "envoi incertain, vérification dans Envoyés"…); while held, neither it
  nor "Répondre à <prénom>…" shows (the bar says the hold). iced draws
  no dashed border: the line's frame is the account's line, solid.
- Boîte d'envoi's rows say each one's state on a chip; their actions are
  the bars' (not repeated on the rows).
- The banner counts the messages that leave by themselves (`queued`,
  `deferred`) with the gestures: "1 message et 2 gestes attendent ici et
  partiront au retour du réseau". Drafts stay here in the MVP and never
  leave: they are not counted.

## 7. Agents' drafts through MCP (S25)

**The right**: the account's "Ce qu'ils peuvent faire" gains, between
the two it had, **"Aussi préparer des brouillons"** (`agents-do =
"drafts"`): rights are ordered (Sprint 2), so "Aussi ranger…" includes
it (Sprint 6's choice). Shown only when agents may read the account.

**The tools**, beside Sprint 6's sixteen (a test holds the list to
exactly these eighteen):

| Tool | Arguments | Does, as the agent reads it |
|---|---|---|
| `create_draft` | `account`; either `conversation` (a reply) with `reply_all` (false), or `to` (1–100 addresses); `cc`; `subject` (new messages only); `text` (plain, at most 100,000 characters); `attachments` (below) | Writes a draft the user will find in Brouillons and in its conversation, marked as prepared by you. You cannot send it; the user reviews and sends it. |
| `update_draft` | `account`, `draft`, and any of `to`, `cc`, `subject`, `text`, `attachments` (which replaces the list) | Replaces what you give in a draft you created, while the user has not edited or opened it. |

- **Attachments** (confirmed: any attachment; what an agent may attach
  is the agent's own setting, not hocus-owl's). Each is either:
  - **a file the agent gives**: `{"name": "devis-v3.pdf", "type":
    "application/pdf", "content": "<base64>"}`, at most **10 MB**
    decoded (a tool call carries it whole; a bigger file is the user's
    to attach), `type` optional (else from the name); or
  - **an attachment of the account's mail**: `{"attachment": 881}`, an
    id `read_conversation` or `list_attachments` gave, of any size;
    refused when its mail is set apart for agents (the agent could not
    read it, so it cannot pass it on).

  Never a path: the background process opens no file an agent names
  (an agent in a sandbox would reach through it files it cannot read
  itself). The MCP process hands a given file's bytes to the background
  process over the link in pieces of 512 KiB (`draft_attach_bytes`,
  under the link's 1 MiB lines), and the daemon stores them as a blob.
  The draft as a whole is checked against the server's size limit (25
  MB on Gmail): over it, the call is refused in words ("This draft would
  weigh 31 MB; Gmail takes at most 25.").
- **Answers**: `{"draft": "d41", "journal": 512, "state":
  "waiting"|"done", "attachments": 2}`.
- **A reply's recipients** are resolved by section 3's rules, as the
  user's would be; `cc` adds to them. **No `bcc`**, no `from`.
- **Refused, in words**: without the right ("In "Perso", the user
  allows agents to read only; drafts need "Aussi préparer des
  brouillons" in the account's settings."); a conversation set apart
  for agents (it cannot read it, so it cannot answer it); a draft not
  its own, or edited or opened by the user since ("The user has taken
  this draft over; create a new one if needed."); an attachment as
  above; Sprint 2's limits (600 gestures a minute).
- **Never**: no tool sends, discards or deletes. Each call is one
  journal record (`create_draft`, `update_draft`), and **Annuler (`z`)
  on `create_draft` removes the draft** (decision 0005's "the draft to
  remove"): the user's gesture, through `discard_draft`'s path. "Tout
  couper", or the right taken back, cancels an agent's drafts not yet
  uploaded.
- **`read_conversation`** gains `drafts`: each draft of the
  conversation with its id, `by` (`"you"`, `"agent:<name>"`, or
  `"elsewhere"`), `edited_by_user`, its recipients, attachments' names
  and text. Agents read the user's drafts under their read right, as
  any of his mail. `search` keeps `in:drafts`.
- **The server's instructions** gain: *"Drafts you prepare wait for the
  user, who reviews and sends them; no tool sends."*

**In the window** (decision 0005): the draft's row in Brouillons and
its conversation's chip say **"brouillon d'un agent"**; opened, the
composer's first line is **"Préparé par <agent> (MCP), à 8:40"** (it
names the agent as it connected, never "ton assistante": Sprint 6's
rule). **Nothing else marks what the agent added** (confirmed): no
highlighted recipient or link, no question at sending, no blocking; the
user reads his draft and sends it. This drops decision 0005's
highlighting and spike 11's `recipients_not_in_the_conversation` and
`links_not_in_the_conversation` (CONT-19): the maintainer's choice of
2026-11-23. The first edit by the user makes the draft his
(`update_draft` refused from then on), which the line then says:
"Préparé par <agent>, modifié par toi". The mockup's sentences "C'est
un brouillon comme un autre… un agent ne peut pas" are not built (no
filler). The marker is local: on Gmail it is an ordinary draft (S25),
and another computer knows it only as a draft.

As built (#116, the maintainer's answers of 2026-11-29): a draft the
user opened and closed unchanged stays the agent's (`update_draft`
refused only while it is open); his first change makes it his. Its
uploads are recorded as the agent's while it is the agent's, so that
they make nothing the user's; MCP's `changes` list them, as `in:drafts`
does. The agent's text read back and given again keeps one signature
(`owl_compose::unsigned`). The chip says "brouillon d'un agent" while
the draft is the agent's (Brouillons and the conversation's row); the
first line is "Préparé par <agent> (MCP), à 8:40" (another day:
"hier 17:48"), then "Préparé par <agent>, modifié par toi". The toast
comes from the `gesture` event of the agent's `create_draft`, which
now names its `draft`.

## 8. The window's places and entry points

- **Nouveau message**: the sidebar's first button, in the account's
  colour, with `c` (the mockup's), in every view, offline too.
- **Brouillons**, in the sidebar between Plus tard and Envoyés, with
  its count: the account's drafts newest first; a row says "À : <qui>"
  (or "À : personne encore"), the subject (or "(sans objet)") and the
  text's start, a chip: "accroché à sa conversation", "nouveau
  message", "brouillon d'un agent", "écrit ailleurs", "changé ailleurs"
  (a conflict waiting); the time saved. A row opens the composer (a
  reply's opens its conversation with it). Empty: "Aucun brouillon".
- **Boîte d'envoi**: section 6.
- **Envoyés** (Sprint 5's) shows sent mail as before; the reader of the
  user's own message shows "Cci : …" from the outbox when it knows.
- **The reader's toolbar** gains, first, **Répondre** `r`, **À tous**
  `a`, **Transférer** `f` (icon only), then Sprint 6's tools; under the
  last message, **"Répondre à <prénom>… `r`"** (not on automated mail,
  a suspect mail, or the user's own). Each message's head gains
  "Répondre" in its menu, for an older message.
- **A row's chip** "brouillon en cours" (or "brouillon d'un agent"),
  then "enregistré hier 17:48", on conversations holding a draft
  (S17); clicked, it opens the draft.
- **Keys**, joining the `?` sheet under "Écrire": `c`, `r`, `a`, `f`,
  `Ctrl ↵`, and in the composer `Échap` (closes it, the draft kept).
  Sprint 6 said `r a f c` did nothing until now.
- **Settings** of an account gain, under its name: **Nom affiché**
  (section 5), **Signature** (one plain text per account), and for a plain server
  **Envoi** (`smtp`, as found) and where drafts live. As built (#116):
  Envoi is the connection's line (Sprint 9's); under Ranger, "Les
  brouillons vont dans : Drafts" or "Les brouillons restent sur cet
  ordinateur : le serveur ne les prend pas", as the gesture session
  found the server.

As built (ticket 11, MVP: drafts on this machine only; Sprint 10 added
the drafts written elsewhere, the agents' drafts and the conflicts to
Brouillons, #110 and #116):

- Nouveau message is not offered on a kept copy (no server to send
  from); `c` neither. `r`, `a`, `f` act on what the reader shows; `a`
  after `*` still checks all.
- Brouillons lists our drafts the user sees, newest saved first; their
  chip is "accroché à sa conversation" (a reply's or a forward's) or
  "nouveau message". Agents' drafts, drafts written elsewhere and
  conflicts have no row nor chip yet (deferred with drafts on the
  server); a conversation's row takes its chip from our drafts only (the
  store's drafted conversations). A reply's row opens its conversation in
  the reader, Brouillons staying in the list's place, the composer under
  it. Its head has the mockup's "Nouveau message"; empty, "Aucun
  brouillon" alone.
- The row's chip "brouillon en cours" is pressed to open the draft, its
  line "enregistré <quand>" ("8:52" today, "hier 17:48" before).
- The toolbar's Répondre, À tous and Transférer answer the
  conversation's newest message not the user's (`message` left to the
  background process); a message's own "Répondre" in its head is not
  built. The toolbar wraps as the mockup's `.rtool` does.
- "Répondre à <prénom>…" names the last mail's sender's first word.
- `mailto:` links are deferred (the MVP cut), to Sprint 8 ([daily-use](daily-use.md)
  section 6).

## 9. What the window shows, in place

Readers show the store with the journal and the outbox applied
(foundations' rule 9): a draft saved here shows at once in Brouillons
and on its conversation; a send shows from Envoyer on. The composer's
foot says where the draft is (section 2). A draft refused by the server
(quota, a refusal in words) keeps its foot's line: "Pas enregistré sur
<Gmail> : <ses mots>", with "Réessayer". "Gmail" is said only of a
Gmail account, else "le serveur" (Sprint 5's rule).

## 10. Toasts and undo

Sprint 6's toast and `z`, with:

| What | Toast | Annuler |
|---|---|---|
| Supprimer a draft | "Brouillon supprimé" | brings it back (section 4) |
| An agent's draft arrives | "<agent> a préparé un brouillon : « <objet> »", with "Ouvrir" | removes it |
| A conflict settled | "Une seule version gardée, sur <Gmail> aussi" · "Les deux versions sont gardées, en deux brouillons" | — |
| A send | none: the outbox's bar says it, with its own Annuler while held | |

**`z` during a hold cancels the send**: the hold is the account's most
recent thing to undo. After the hold, a sent mail cannot be undone; `z`
goes on with the records before it. Saving a draft is not undoable by
`z` (the editor's Ctrl+Z is); an opening's read stays out too (Sprint
6).

## 11. The journal and the outbox: states and replay

- **Drafts' records** (`save_draft`, `create_draft`, `update_draft`,
  `discard_draft`) follow Sprint 6's states (`recorded` → `waiting` →
  `sending` → `done`, `checking`, `refused`, `cancelled`, `undone`) and
  its sender: one at a time per account, in order, on the watch
  connection (DONE, the record, IDLE), steps committed one by one, an
  outcome the client could not see settled by reading the server (the
  marker search), never by sending again. A `save_draft` still waiting
  when a newer one of the same draft is recorded is **cancelled**: only
  the newest version goes (SYNC-41).
- **After a crash** (S30): a `save_draft` left `sending` becomes
  `checking`: the marker searched, then the next step. An outbox entry
  `submitting` becomes `unknown`; `accepted` goes on to its copy; `held`
  is held again.
- **Agents' records** are checked when recorded (the right, the
  limits, set apart), as Sprint 6's.

## 12. The background process's side

### The gesture session's guard: the new forms

Deferred (MVP, 2026-11-23): the gesture session's `APPEND` (to Drafts and to a plain server's Sent) is not built; both guards still refuse every `APPEND`.

Sprint 6's guard (triage.md section 12), plus exactly:

| Verb | Only when |
|---|---|
| `APPEND` | to the `\Drafts` mailbox with flags `(\Draft \Seen)`; or, on a `ClientSaves` plain server, to `\Sent` with `(\Seen)`; an optional date; **one literal**, of at most the account's limit (`APPENDLIMIT`, else 35 MB), whose bytes the guard skips. Any other mailbox, flag set or a second literal: refused |
| `UID SEARCH` | already a reading verb: `X-GM-RAW "rfc822msgid:…"` and `HEADER Message-ID` included |
| `UID MOVE` | Sprint 6's: to `\Trash` covers a replaced or discarded draft, from `\Drafts` (selected) |

Still refused: `EXPUNGE`, `CLOSE`, `\Deleted` on Gmail, `DELETE` but
Sprint 6's, `CREATE` of a Drafts or Sent mailbox, an `APPEND`
anywhere else. A refusal is a bug: the account in `error`, counted by
`status --wire`, as before.

### The SMTP guard (`owl-smtp`)

Every line the SMTP connection writes is read, in every build, against
the outbox record the session was opened for:

| Line | Only when |
|---|---|
| `EHLO`, `STARTTLS`, `AUTH XOAUTH2`/`AUTH PLAIN`, `NOOP`, `RSET`, `QUIT` | always (the AUTH line's secret skipped, never logged) |
| `MAIL FROM:<a>` | `a` is the account's address, the record's; `SIZE=` its size |
| `RCPT TO:<r>` | `r` is one of the record's recipients, each once |
| `DATA` | after at least one accepted `RCPT` |
| the message | its bytes hash to the record's blob |

Anything else (`VRFY`, `EXPN`, `BDAT`, another address, other bytes) is
not written: the record goes `rejected` with "hocus-owl a refusé
d'envoyer : un défaut de hocus-owl", the account to `error`, and
`status --wire` counts it. The guard is the last wall behind the types:
a send needs a record, which needs the window's gesture.

As built: the guard also reads each answer, so `MAIL`, `RCPT` and `DATA`
go only once the answer before them came, `RCPT` only after `MAIL` was
accepted, one `MAIL` per session; `MAIL`'s only parameter is `SIZE=`;
`AUTH` and the transaction only under TLS; the message is held whole
until its final dot and let through only when it hashes to the record's
blob (with or without the CRLF the dot's line adds). Its verbs are
counted as `SMTP MAIL`, `SMTP MESSAGE`… beside IMAP's in `status --wire`.
Deferred (MVP, 2026-11-23): STARTTLS on 587 for plain servers; owl-smtp
connects with implicit TLS (Gmail's 465) only.

### Mail safety, in this sprint

The hard rules stand (needs §6, `CLAUDE.md`): never delete mail on a
server, never empty a folder, never send without the user's gesture,
agents never send nor delete. This sprint adds:

1. **Sending**, only from the outbox, only on the window's `send`, only
   once per record; an uncertain send settled by reading, never by
   sending again.
2. **Moving a draft to `\Trash`**: a version we replaced (ours), or the
   user's Supprimer. Nothing is deleted for good; hocus-owl never
   empties the Trash. A replaced version is the user's own draft being
   replaced, the deletion needs §6.3 allows (spike 7).
3. **APPEND**, only to Drafts, and to Sent on a plain server.

"Absence on a server is never a deletion here" keeps holding: a draft
version gone from the server stays in the store (its versions list
reads it).

### The link

Protocol 1: additions only.

| Request or event | What it does |
|---|---|
| `draft_open {account, conversation?, message?, mode: new\|reply\|reply_all\|forward, mailto?}` | creates a draft with its resolved fields (section 3), or returns the conversation's existing one; answers its fields and lines ("tu étais en copie cachée"…) |
| `draft_save {account, draft, to, cc, bcc, subject, text, attachments}` | the whole draft, at most once a second; answers when committed |
| `draft_attach {account, draft, path}`, `draft_detach {account, draft, attachment}` | a file the user chose copied into the store (refused on an `mcp` connection: the daemon opens no path an agent names); one removed |
| `draft_attach_bytes {account, draft, name, type?, piece, last}` | an agent's file, in pieces of 512 KiB (base64), 10 MB at most; `mcp` connections only |
| `draft_attach_mail {account, draft, attachment}` | an attachment of the account's mail added to the draft (for an agent, refused on mail set apart) |
| `draft_close {account, draft}` | the composer closed: the upload goes now. A connection that ends closes the drafts it had open the same way (section 4) |
| `draft_discard {account, draft}` | the user's Supprimer (refused on an `mcp` connection) |
| `draft_resolve {account, draft, keep: mine\|other\|both}` | the conflict sheet's answer |
| `send {account, draft}` | the outbox record; **refused on any connection but `window`** |
| `outbox {account, entry, do: cancel\|resend\|keep_as_draft\|reopen}` | Annuler, Renvoyer, Garder en brouillon, Rouvrir en brouillon |
| `set_account` | gains `display_name`, `signature`, `smtp` |
| event `draft {account, draft, state, saved_at, words}` | the foot's line, the rows' chips, a conflict (as built: the window reads where the draft stands on the server from the store) |
| event `outbox {account, entry, state, hold_ms, words}` | the bar and Boîte d'envoi |

`undo` (Sprint 2's) covers `discard_draft`, an agent's `create_draft`
and a held send.

**Configuration**, per account, in `defaults.toml`: `display-name =
""`, `signature = ""`, `smtp = ""` (found when empty, plain servers
only). The undo delay is not a setting (10 seconds, confirmed).

As built (MVP, 2026-11-23: drafts stay here, Gmail sends, agents write
no draft; Sprint 10 added drafts on the server, `draft_choose` (the
conflict's answer, in place of `draft_resolve`) and the agents' drafts
below):

- Not built: `draft_resolve`, `mailto`, `set_account`'s `smtp`
  (Sprint 9's servers take its place). `display-name` (empty: the address alone in `From`) and
  `signature` join the configuration (Sprint 10, #151): the signature is
  kept trimmed, a `-- ` typed above it left out, 20 lines and 2,000
  characters at most; the background process puts it under a draft's
  text when it makes the draft (`\n\n-- \n` then the signature), never
  when it opens one again. The settings sheet shows "Nom affiché" and
  "Signature" in its part "Écrire" (window-reading.md section 9); both
  are sent on Enter (the name) or as the sheet closes, one request after
  the other.
- **Who**: an `mcp` hello is refused every draft request but its own
  three, and `outbox` (`not_allowed`); `draft_discard`, `send` and
  `outbox`'s `resend` need a `window` hello; the CLI does the rest.
- **Agents' drafts** (Sprint 10, #113): `create_draft {account,
  conversation?, reply_all, to, cc, subject?, text, attachments}` and
  `update_draft {account, draft, to?, cc?, subject?, text?,
  attachments?}`, `mcp` hellos only, take the place of `draft_open` and
  `draft_save` for an agent: one request, one record, checked whole
  before anything is written. `draft_attach_bytes {account, name,
  type?, staged?, piece, last}` names no draft: the pieces are kept in
  the background process's memory for the connection (10 minutes at
  most, 30 MB a connection) until a draft's request names the file,
  `{"staged": n}`; an attachment of the mail is `{"attachment": id}` in
  the same list (`draft_attach_mail` is not a request of its own). So a
  refused file, or a draft over the server's limit, writes nothing. An
  agent's record holds no version: it ends with nothing sent, and the
  drafts' pass builds and uploads the draft as any other.
- `draft_open` also takes `draft` (a draft opened again: Brouillons, its
  row's chip). A reply or a forward names its `conversation`; the message
  answered is `message`, else the conversation's newest not from the
  user (every account's address), read whole (headers only: refused,
  `not_copied`). A forward's files are copied into the draft at once; its
  quote and the parts its HTML names are built again from the message
  answered at Envoyer (not kept in the draft; gone or not whole by then,
  the mail goes without its quote). The remote images the reader loaded
  are not carried: they become their `alt` text. Its answer is the draft
  (fields, files, `answered`, `saved_at`); the window reads the quote's
  line from the message answered.
- `draft_save` takes the fields only; its `attachments` is not read
  (files change through `draft_attach` and `draft_detach`). The pace of
  once a second is the window's.
- `draft_attach` reads a regular file by its absolute path, 25 MB at
  most, its type from its extension. `draft_close` uploads nothing.
- `send` refuses a plain server's account (`gmail_only`); in one job on
  the store's writer it builds the bytes (`owl-compose`, Gmail's limits or
  the SMTP `SIZE` last seen) and writes the entry `held`. `outbox` moves
  an entry only from the states its button shows in: `cancel` from
  `held`, `resend` from `not_found` and `unknown`, `keep_as_draft` from
  `queued`, `deferred`, `not_found`, `unknown`, `reopen` from `rejected`.
- `undo` from the user's programs cancels the newest entry still `held`
  first: its answer's `entry` names it, `undone` is 0.
- A discard of a draft never on the server is recorded `done` at once
  (nothing to move to a Trash), so no record waits behind it; Annuler
  then cancels it and brings the draft back.
- The events, per writer job: `gesture`, then `draft`, then `outbox`,
  each when it differs from the last told; `outbox` also names its
  `draft`, and `hold_ms` (10,000) is on `held` only.

## 13. The store: migration 0009

Under Sprint 2's rules (only adds, every row kept, tested with rows;
`journal` rebuilt as 0007 did, its rows and ids kept):

- **`drafts`**: id; origin (`user`, `agent:NAME`), `edited_by_user`;
  mode (`new`, `reply`, `reply_all`, `forward`); the conversation and
  the message answered (by stable identity); From; To, Cc, Bcc (JSON);
  subject; text; the threading headers fixed at creation; the base
  (`gm_msgid`, or mailbox, UIDVALIDITY, UID) and `changed_since_base`;
  state (`open`, `closed`, `conflict`, `gone_elsewhere`, `sending`,
  `sent`, `discarded`); created, saved, uploaded times.
- **`draft_versions`**: (draft, number, Message-ID, blob, size, saved
  at, words, where written: `here`, `elsewhere`; server identity; state:
  `local`, `on_server`, `replaced`, `trashed`; the record that made it).
  The size is what, with the Message-ID, recognises a version the copy
  brings back.
- **`draft_attachments`**: (draft, blob, name, type, size, order).
- **`outbox`**: id; draft; Message-ID; the bytes' blob (with and
  without `Bcc:` for a plain server's copy); envelope (From, every
  recipient); state (section 6's enum); attempts, next try (monotonic,
  not stored: recomputed at start), the server's words; held, accepted,
  sent times; the sent copy's state (`server_saves`, `pending`,
  `appended`, `found`, `none`); the message found in Envoyés.
- **`messages`** gains `draft` (a `\Draft` message, kept out of
  conversations' counts) and its draft's id when ours; `meta` gains
  `sent_copy` (`server` or `client`) and the server's `APPENDLIMIT` and
  SMTP `SIZE` as last seen.
- **`changes`** gains `draft` and `outbox`: what a change names besides
  a message and a record, so the link's `draft` and `outbox` events say
  which.
- The journal's kinds gain `save_draft` and `discard_draft`, its
  origins `send` (the draft's removal after a send). Kinds are not
  checked, but origins are: `journal` is rebuilt to widen that check.
- **Search**: drafts are left out of every query, `in:anywhere`
  included; only `in:drafts` finds them.
- **Blobs**: a draft's files, versions and sends may use the disk's
  reserve the copy leaves free (SYNC-08), and are written while the
  copy is paused; the start's sweep keeps them, and erasing a message
  leaves a blob a draft names.
- **"Tout couper"** cancels an agent's records not yet sent, and with
  its `create_draft` its draft, unless the user edited it: his work is
  kept. Annuler on the agent's draft still removes it, edited or not:
  what the user asked.

## 14. Tests

Logic headless; the look is the maintainer's, on screenshots. Each new
test runs in a row under load before its merge (20 times when it
depends on time or concurrency, 5 otherwise: `CLAUDE.md`).

**The bench grows** (no fake server exists for SMTP; the roadmap allows
"a small scripted responder only when nothing else reproduces it"):

- **An SMTP responder of ours** in `owl-bench`, in the test's process,
  on 127.0.0.1 with its own test certificate: EHLO with `SIZE`,
  `AUTH XOAUTH2` against the bench's tokens and `AUTH PLAIN` against
  `owl`/`owl-bench`; scripted per step (greeting, EHLO, AUTH, MAIL,
  each RCPT, DATA, the final dot): a 2xx, 4xx or 5xx with enhanced
  codes, a delay, a cut, **a cut after receiving the final dot, with
  the message kept or not**; it records every line and message. A kept
  message is filed by `doveadm save` into the Dovecot account's Sent
  (Gmail mode, `ServerSaves`) or not (plain mode). It delivers nowhere
  else: no mail leaves the machine. As built: TLS from the first byte
  (465) or after `STARTTLS` (587); a script may target one session by
  words its lines hold (a recipient); in Gmail mode the copy in Sent is
  threaded by its references through the Gmail layer, as Gmail puts a
  reply sent in its conversation. The fault proxy sits in front of it
  without reading SMTP (`Proxy::smtp`: TLS from the first byte), so only
  its faults on bytes and connections apply there; SMTP's own steps are
  the responder's script.
- **The Gmail layer** learns drafts: `APPEND` to Drafts gives a message
  in All Mail labelled `\Draft`, `APPENDUID` in Gmail's form, a thread
  from `In-Reply-To`/`References` (the layer's `thread()`); `UID SEARCH
  X-GM-RAW "rfc822msgid:…"`; `\Deleted` + `EXPUNGE` in Drafts leaving
  the message in place (spike 7, for the guard's tests); "the phone"
  replaces a draft as Gmail's web page did (a new `X-GM-MSGID`, the
  same thread, the old one gone). As built, also: `UID EXPUNGE` and
  `CLOSE` in Drafts leave it too; any other `X-GM-RAW` is refused `NO
  [CANNOT]`; a draft moved to the Trash keeps its `\Draft` label (spike
  7); `APPENDLIMIT=35651584` after login (spike 6's capture). Gmail sets
  a thread as it stores a message, the layer only once Dovecot has: until
  then the layer's answers to every other connection wait, so no client
  sees a new draft (or a sent copy) outside its thread.

| Pitfall or scenario | Test |
|---|---|
| The guards | IMAP: `APPEND` to INBOX, to Drafts without `\Draft`, two literals, over the limit, to Sent on Gmail: never written; SMTP: another `MAIL FROM`, a recipient not in the record, other bytes, `VRFY`: never written, the account in `error` |
| Sending is the window's | `send` on an `mcp` and a `cli` connection refused; no `GestureKind` sends (a test over `GestureKind::ALL`); no MCP tool sends (the list of eighteen) |
| SYNC-12, CONT-37 | ten saves over a test clock's 30 minutes, then a send: at every point Drafts holds at most one of ours; the Trash the replaced ones; after the send, none in Drafts; no `\Deleted`, `EXPUNGE` or `CLOSE` in the proxy's record |
| SYNC-13, S16 | the phone replaces our draft: unchanged here, taken silently; changed here offline, then online: nothing uploaded or sent, the conflict raised with both texts; each of the three answers leaves the right drafts on the server; a send of a draft whose base changed stops at the check |
| SYNC-14 | the proxy cuts after an `APPEND` was answered: `checking`, one search by marker, no second APPEND, one draft; the same with the APPEND not taken: exactly one more APPEND |
| SYNC-20 | the responder cuts after the final dot, message kept: `unknown`, `checking`, `sent` through Envoyés, one submission; not kept: `not_found` after the (test clock's) 5 minutes, nothing resent until "Renvoyer", which sends the same bytes; a kill during `submitting`: `unknown` at restart |
| SYNC-21 | two `send` within 10 ms: one record, one submission; a restart during the hold: held again, one submission |
| SYNC-22 | plain server, the Sent APPEND answered `NO [OVERQUOTA]`: `accepted`, the copy pending, nothing resubmitted; room back: one APPEND |
| SYNC-23 | three queued: A gets `552 5.7.0` (rejected, its words), B `451 4.3.0` twice then 250 (sent after backoff), C 250 at once (not waiting for B) |
| SYNC-11, CONT-38 | Gmail mode: no APPEND to Sent, one copy found by Message-ID; plain: one APPEND; a plain server that files its own: two copies seen, the account `ServerSaves`, the next send without APPEND |
| SYNC-24, CONT-01 | two accounts; a reply to A's mail while B is current: the session authenticates as A, From is A's; a new message from B's view leaves from B |
| CONT-02 | the DATA bytes hold no `^Bcc:` line; RCPT TO has the Bcc address; the plain server's Sent copy has its `Bcc:`; a reply-all where the user was Bcc'd becomes a reply, with its line |
| CONT-03, CONT-04 | the catalogue's fixtures: `+tag`, case, dots on gmail.com only, the other account's address removed and said; Reply-To and List-Post; Mail-Followup-To |
| CONT-32, CONT-50, SYNC-85 | a parent with 40 References: the draft reopened two days later, sent: In-Reply-To, References trimmed under 998 keeping the first and last two, in every draft version too; "RE : TR : Compte rendu" gives "Re: Compte rendu"; through the Gmail layer, the reply joins the conversation |
| CONT-33, CONT-34 | a reply to HTML with `<style>`, `position:absolute`, a remote image and `<link rel=preconnect>`: none in the output, the quote a `blockquote.gmail_quote`, the attribution in French; no request made |
| CONT-35 | a forward of mixed[related[html `cid:logo`, `logo`], `photo` unreferenced, pdf]: `logo` kept in related, `photo` and the PDF attachments, three binary parts |
| CONT-39, CONT-22 | "Compte rendu réunion de l'équipe produit — novembre 2026 (version finale).pdf" and a 120-character accented subject: every line ≤ 78, no byte ≥ 0x80, `filename*` and `name=` decode to the name, the Message-ID's right side the From domain, Date `+0100` in Paris in November (TZ set for that test) |
| CONT-40 | a 2,000-character paragraph: quoted-printable soft breaks, decoded back as one line; the quote's `> ` per depth |
| CONT-14 | `mailto:x@y?attach=/etc/passwd&attachment=~/.ssh/id_ed25519&bcc=z@z&body=hi` opens a draft with To `x@y`, body "hi", nothing else |
| CONT-27, SYNC-95 | a 30 MB attachment: refused before sending, in words; a draft over quota stays here with its line, then goes once |
| CONT-05 | "Voir le rapport en PJ." with nothing attached: the question; "pièce jointe" only in the quote or the signature: none; "joint" inside "rejoint": none; one attached: none |
| Agents' attachments | a 9 MB file given as bytes: one blob, the draft's part; 11 MB: refused; an attachment of the conversation by id: added; one from mail set apart: refused; a draft over 25 MB: refused in words; `update_draft` after the user's edit refused; no request names a path on an `mcp` connection |
| Discard | Supprimer: the versions in the Trash; Annuler before sending: nothing reached the server; after: the draft back here and uploaded once; an agent's `discard_draft` unrecordable |
| S17 | a reply closed mid-sentence: the conversation's row "brouillon en cours"; reopened with its text and caret |
| S30, for writing | a kill at each step of a draft's upload and of a send: each ends done once (one draft, one submission) |
| MCP | exactly eighteen tools; `create_draft` (reply, reply-all, new, with attachments) and `update_draft` through rmcp's child-process client; each refusal's words; `z` in the window removes the agent's draft |
| Suggestions (CONT-57) | the catalogue's fixture: "jea" at work gives `jean@…` first, on the personal account `jeanne@…`; `news@` and the list never offered |
| Store | 0009 on a version-8 store (0008 is Sprint 6's place modseq) with rows and Sprint 6 records: every row kept; our version, coming back through the copy, linked and kept out of the conversation's counts |
| Window (simulator, a seeded store, a fake link) | the composer's lines for each mode; chips from a pasted list; an incomplete address blocking Envoyer; Ctrl+Z and redo by word; `draft_save` at most once a second, at once on Fermer; the quote folded and unfolded; the outbox bar's states and Annuler; `z` during the hold; Brouillons' chips; the conflict sheet's requests; `r a f c` and `Ctrl ↵` |

**On the Gmail test account, on purpose only** (`gmail::`, ignored,
the `hocus-owl-test-account` label checked first). **Every send goes to
the test account's own address only**: the harness refuses any other
recipient before the outbox is written. The tests: a new draft saved
ten times, one draft in Gmail's Drafts, the others in the Trash
(replaying spike 7's case A); a reply's versions in the original's
conversation (case B); "the phone" (the helper, through IMAP, as the
web page did) replacing a draft: taken here; a send to itself through
`smtp.gmail.com` with GOA's token: one copy in Sent, found by
`X-GM-RAW "rfc822msgid:"` [?: works], its Message-ID kept [?], whether
Gmail keeps the Bcc in it [?] (the catalogue's open questions 5 and 14);
the proxy between us and Gmail's SMTP cutting after the final dot: the
send found in Sent, not resent; the `APPENDLIMIT` and `SIZE` Gmail
announces; the discard and its undo. The helper plays the phone and
may write to the test account; nothing else does.

**By the maintainer, by hand, on the test account** (the phone cannot
be scripted): a draft started here, edited in the Gmail app (online,
then offline), finished here: one draft, his words kept; the conflict
sheet when both changed (the catalogue's open question 4).

## 15. The path to real mail

1. **The test account**, in the window: new messages, replies,
   reply-all with a PDF, forwards, drafts closed and reopened, edited
   on the phone and in the web page, Supprimer and its undo, sends to
   itself online, offline, and with the network cut during a send;
   Gmail's web page and the phone checked each time. Then the
   secretary with "Aussi préparer des brouillons" on it.
2. **One real account**: drafts first (nothing leaves); then the first
   sends, to himself, then to people, by his own hand. Then the
   secretary's drafts there, when he chooses.
3. The acceptance steps, in French, in `docs/acceptance/sprint-7.md`.

## 16. The mockup: what its "Au Sprint 7" view adds

The approved mockup's full view shows writing with notifications
around it. Before tickets, its new **"Au Sprint 7"** view shows Sprint
6 plus this spec (the scenarios 16–20, 25 and 34 open in it), and
changes:

- **Present**: Nouveau message and `c`, Brouillons, Boîte d'envoi while
  something waits, Répondre, À tous, Transférer, "Répondre à <prénom>…",
  the composer, the outbox's bar, the conflict sheet, the drafts' chips, "Aussi préparer des brouillons" in the
  account's settings, the keys sheet's "Écrire".
- **Absent**: bubbles and quiet hours (Sprint 8).
- **The hold**: 10 seconds, not 5.
- **No versions panel**: the weekly report's composer is a plain one
  (the panel stays in "Complète (v1)").
- **An agent's draft**: "Préparé par secretaire (MCP), à 8:40", without
  the explaining sentences.
- **The composer's foot**: "Enregistré sur Gmail, 8:52"; the reply-all
  line "Ta réponse arrivera dans la même conversation…" is not built
  (no filler).
- **Brouillons**: an agent's draft's chip is "brouillon d'un agent";
  the weekly report's is "nouveau message", not "5 versions".
- **Not drawn**, said here only: the recipients' suggestions, the
  signature, the "Cc Cci" link, the attachment check's question.

Two fixes apply to every view: a long draft's text scrolls under the
composer's foot instead of running over it, and an agent's reply in
Brouillons no longer reads "Re: Re:".

## 17. Left for later

| What | When |
|---|---|
| A notification for a send stuck or refused while the window is closed; being the desktop's `mailto:` handler | Sprint 8: [daily-use](daily-use.md) sections 5 and 6 (with `mailto:` links, the MVP cut's) |
| Pruning replaced draft versions and the outbox's bytes | Sprint 8, with the journal's: [daily-use](daily-use.md) section 11 |
| Gmail's send-as aliases ([#103](https://github.com/mattboll/hocus-owl/issues/103)) | Sprint 10 |
| A signature with an image or HTML ([#102](https://github.com/mattboll/hocus-owl/issues/102)) | Sprint 10 |
| Rich text in the mails written: bold, lists ([#104](https://github.com/mattboll/hocus-owl/issues/104)) | Sprint 10 |
| Spell checking, sending later at a set time, templates | when asked |
| A versions panel in the composer (S16; the mockup's full view) | when asked |
| A forwarding tool for agents (CONT-19); highlighting what an agent added | not planned (dropped 2026-11-23) |
| Completion in the text (S18) | never, unless a real autocomplete is asked |
| Encryption and signatures (CONT-16, CONT-17) | not planned |

## Settled here, and why

Technical choices the docs settle, said so the maintainer can disagree:

1. **Drafts on IMAP, replaced by APPEND then a move to `\Trash`** on
   every server (spike 7, decision 0002): one draft on Gmail, nothing
   deleted for good; the same rule everywhere is one rule to test.
2. **A new Message-ID per draft version, and one more for the sent
   message**: each version's is its upload marker (SYNC-14) and can be
   searched without matching another; the sent message's never changes
   (SYNC-20). A new message's versions chain by `References`, as spike
   7 proved keeps one conversation.
3. **Sending is an outbox, not a gesture kind**, created only by the
   window's connection: Sprint 2's "no kind sends" stays true by the
   types, and the SMTP guard checks every submission against its
   record.
4. **lettre for the SMTP connection only, mail-builder for the
   message**: lettre's connection lets us drive each step (SYNC-20 needs
   to know whether the final dot was sent) over our own guarded stream;
   mail-builder lets us set every header CONT-39 needs. Both permissive.
5. **Our own SMTP responder in the bench**: no SMTP server is in the
   bench, and the cases SYNC-20 to SYNC-23 need (a cut after the final
   dot with the message kept or not, a code at each step) are scripted
   behaviour, which the roadmap allows.
6. **Plain text, sent with an HTML twin, quoted-printable, not
   hard-wrapped**: what Gmail and Outlook show well and fold, without
   format=flowed's encoding trap (CONT-40).
7. **The undo of a discard re-uploads** the draft rather than moving it
   out of the Trash: it does not depend on Gmail's untested behaviour
   for a mail moved out of its Trash into Drafts.
8. **An uncertain send on a plain server asks at once**: such a server
   keeps no copy to check, and principle 7 forbids resending blind.
9. **Gmail files the sent copy; a plain server gets an APPEND**, and a
   plain server that files its own is detected from the first send
   rather than by a test mail.
10. **Forwards are inline**, as Gmail's are, with every part carried
    once (CONT-35).

## Choices, confirmed

The maintainer's answers of 2026-11-23.

1. **The editor**: plain text; an HTML version is generated at sending.
   Rich text comes in Sprint 10 ([#104](https://github.com/mattboll/hocus-owl/issues/104)).
2. **Undo after Envoyer**: 10 seconds, like every toast.
3. **Drafts to Gmail**: 30 seconds after the last keystroke, and when
   the composer closes.
4. **Old draft versions**: left in Gmail's Trash, which Gmail purges
   after 30 days; hocus-owl deletes nothing on the server.
5. **An agent's draft adding someone not in the conversation**:
   nothing; no question at sending, no blocking, no highlighting of
   what the agent added.
6. **Recipients' suggestions**: the people this account wrote to
   (CONT-57). Completion in the text stays dropped (S18).
7. **Signature**: one plain-text signature per account, in its
   settings; with an image or HTML in Sprint 10 ([#102](https://github.com/mattboll/hocus-owl/issues/102)).
8. **From**: the account's own address only; Gmail's aliases in Sprint
   10 ([#103](https://github.com/mattboll/hocus-owl/issues/103)).
9. **No versions panel in Sprint 7**: only the conflict sheet, when both
   devices changed the same draft (the panel stays in the mockup's full
   view).
10. **Agents' drafts may hold any attachment** ("c'est au niveau de
    l'agent que chacun peut régler"): a file the agent gives, or one
    already in the account's mail; the user still sends; no tool sends.
11. **The attachment check** before sending: yes, on a fixed list of
    words, in the new text only.

## Choices to confirm

None left.
