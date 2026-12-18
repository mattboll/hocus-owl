# Sprint 6: triage

Status: **proposed**, for the maintainer's approval; his answers of
2026-11-22 are in "Choices, confirmed" at the end. Tickets: [sprint-6-tickets.md](sprint-6-tickets.md). The
reference is the approved mockup
([mockups/index.html](../../mockups/index.html): its "Complète (v1)"
view, minus writing and notifications, and its "Au Sprint 6" view,
section 15), with the maintainer's words since. Built on
decisions [0002](../decisions/0002-sync-protocol.md) (IMAP, deltas,
the journal) and [0005](../decisions/0005-mcp-server.md) (agents'
gestures), spikes 6 and 11, and Sprints 2–5
([foundations](foundations.md), [copy](copy.md),
[search-mcp](search-mcp.md), [window-reading](window-reading.md)),
which it extends and does not redesign.

## In one page

hocus-owl starts **changing mail on the server**, and only through one
path: every gesture is a **journal record**, written before anything is
sent, holding its undo; the background process alone sends it, as
**deltas** (`+FLAGS`, `-X-GM-LABELS`), on a second, explicit wire guard
that knows exactly which commands a gesture may send. Nothing
expunges, nothing empties; the two deletions this sprint allows are
narrow and named (section 12, "Safety").

In the window: **checkboxes** and "Tout cocher" (in the list and in
search results), a **batch bar** ("Ranger", "Lu", "Plus tard",
"Corbeille"), Gmail's keys (`x e ⇧I ⇧U b # z`), **toasts with
Annuler**, opening a mail **marks it read**, a fold's **"Ranger"**,
**Plus tard** (a reminder: a label the phone sees, brought
back by hocus-owl, late if the computer was off), the **Trash** as the
user's own confirmed gesture, and **importance**: written to you
directly (Sprint 5), or an agent's mark, which "Pas important" removes. Through
MCP, **agents tidy** (read, archive, labels, later, important) as the
user would, with the same undo, under the account's "do" right, never
on mail set apart; they never send, delete nor trash.

Offline or signed out, gestures show at once and wait, said in place;
they leave in order when the account is back. With the phone acting
meanwhile, both changes stand (S29). After a crash, a gesture in flight
is checked against the server and finished, never done twice (S30).

| Scenario | What this sprint gives it |
|---|---|
| S8 | "Ranger" a whole fold; agents' labels counted on its line |
| S10 | The reason line; an agent's mark (a label), and "Pas important" to remove it. His own rules are dropped (2026-11-22): finer importance is the assistant's |
| S12, S13 | Plus tard: tomorrow 9:00, next week, a date months away; back at the top, unread, "revenu"; late after the computer was off |
| S14 | Mark unread: kept at the top, unread, no other ceremony |
| S15 | Gmail's own snooze seen as what it is through IMAP (an archive, then a return), named "de retour dans la boîte" |
| S24 | Agents' tidying tools, their rights, their toasts, the same undo |
| S27, S28 | Ten checked, one gesture, the phone follows in seconds; Annuler puts all ten back as they were |
| S29 | Deltas, never states: both the phone's change and ours stand |
| S30, for gestures | A batch in flight at a crash is checked and finished at the next start, never half, never twice |

## 1. Programs and crates

| Crate | In Sprint 6 |
|---|---|
| `owl-types` | The gesture kinds and their fields; `Trash` and `Untrash` as user-only kinds an agent's record cannot hold |
| `owl-store` | Migration 0007; the journal's targets, outcomes, steps and replay order; what readers show; Plus tard and the conversations' marks |
| `owl-imap` | **The gesture session** and its own guard (section 12), beside the read-only `ReadSession`, which does not change |
| `owl-sync` | **The sender**: each account's records sent in order, checked, settled; the Plus tard clock |
| `owl-link`, `owl-daemon` | The gesture requests and events, the new settings |
| `owl-mcp` | Nine tidying tools (section 10) |
| `owl-window` | Checkboxes, the batch bar, toasts, the Plus tard picker and place, the Trash sheet, importance's line and "Pas important", "Ce qu'ils peuvent faire" |
| `owl-words`, `owl-config` | The new words; the archive folder, the labels' names |
| `owl-bench` | The Gmail layer learns `STORE ±X-GM-LABELS` and moves to and from Trash; "the phone" acts during a gesture |

`owl-store` still knows no IMAP: the sender (in `owl-sync`) reads the
records, resolves UIDs, sends through `owl-imap`, and hands the
answers back to the writer thread. The window and the MCP server never
send anything: they record through the link.

## 2. The gestures

**A gesture acts on conversations**, as the phone does (SYNC-34): the
window and the tools name conversations; the background process
records, at that moment, the messages each kind touches (archive: those
in the inbox; read: those unread…), each by its stable identity
(`X-GM-MSGID`, else the local id; SYNC-41) with **the attributes it
touches as they were**: that is its undo. A message arriving in the
conversation afterwards is not touched; on Gmail it brings the
conversation back to the inbox, as Gmail does (SYNC-34).

**On Gmail** everything happens in `\All`, by `UID STORE` of deltas on
the All Mail UIDs, resolved from the store at sending time, never
recorded earlier (SYNC-41); a label is never a folder move (SYNC-03,
CONT-31). **On a plain IMAP server** flags are stored where each
message is, and leaving the inbox is a `UID MOVE` whose `COPYUID`
re-points the store's location (UIDPLUS; section 12 for servers
without).

| Gesture | Locally, at once | Gmail | Plain IMAP | Its undo |
|---|---|---|---|---|
| **Lu** (`mark_read`) | read | `+FLAGS (\Seen)` | `+FLAGS (\Seen)` | `-FLAGS (\Seen)` where it was unread |
| **Non lu** (`mark_unread`) | unread, kept at the top until opened | `-FLAGS (\Seen)` on the newest message received: never a reply the user sent nor a draft, so a plain server's INBOX shows it unread too (the maintainer, 2026-11-23) | the same | `+FLAGS (\Seen)` |
| **Ranger** (`archive`) | read, out of the inbox | step 1 `+FLAGS (\Seen)`; step 2 `-X-GM-LABELS (\Inbox)` | step 1 `+FLAGS (\Seen)` in INBOX; step 2 `UID MOVE` INBOX → the archive folder (below) | `+X-GM-LABELS (\Inbox)`, or `UID MOVE` back to INBOX; `-FLAGS (\Seen)` where it was unread |
| **Remettre dans la boîte** (`move_to_inbox`) | in the inbox | `+X-GM-LABELS (\Inbox)`, and `-X-GM-LABELS` of a Plus tard label | `UID MOVE` to INBOX from the archive or a Plus tard folder | the reverse |
| **Plus tard** (`later`) | out of the inbox, in Plus tard, with its time | step 1 `+X-GM-LABELS ("Plus tard/2026-12-03")`; step 2 `-X-GM-LABELS (\Inbox)` | `UID MOVE` INBOX → `Plus tard/2026-12-03` (created when missing) | back to the inbox, the label removed |
| **Label** (`add_label`, `remove_label`; agents only) | the label | `±X-GM-LABELS ("name")` | not offered (section 10) | the reverse |
| **Important** (`mark_important` by agents; `unmark_important` by agents or the user's "Pas important") | the red dot | `±X-GM-LABELS ("Marqué important")` (section 9) | `±FLAGS ($Important)` (RFC 8457), where the server keeps keywords | the reverse |
| **Corbeille** (`trash`; the user only) | out of every list but Corbeille, its place (section 11), and `in:trash` | `UID MOVE` `\All` → `\Trash` | `UID MOVE` → `\Trash` | section 11 |

- **Order inside a gesture**: what adds comes before what removes
  (SYNC-04's rule applied to labels): a crash between the steps of
  Plus tard leaves a mail with both labels, still in the inbox, never a
  mail in neither. Each step's completion is committed before the next
  (SYNC-06).
- **"Ranger" reads and archives**, in the window and through
  MCP's `archive` (the mockup's `e`): one gesture, one undo. Archiving
  without reading is not offered (confirmed).
- **Opening a conversation marks it read** from this sprint on, at
  once, `j` and `k` included, as Gmail does (confirmed): a `Lu`
  record of origin `window`, marked as not undoable (z skips it; "Non
  lu" is its inverse), without a toast. Opening also ends "kept at the
  top" and "revenu". One exception (the maintainer, 2026-12-17): the
  conversation the window opens by itself after a gesture (the next one
  down, section 6) is not read by being shown. It is marked read once
  the user acts in it (a scroll or a click in it, one of the reader's
  keys, an answer) or stays on it 5 seconds, counted on the monotonic
  clock while the window has the keyboard; until then it stays unread,
  so that the last gesture of a run does not take a mail never read out
  of bold (S14, S27). "Non lu" on it keeps it unread while it is shown.
- **Non lu keeps the conversation at the top** of the inbox until it is
  opened or archived: a local mark only (the phone shows it unread at
  its date). It is S14's "two-minute snooze"; the mockup's "Dans 2
  minutes" in the Plus tard picker is not built (confirmed).
- **The archive folder on a plain server**: its `\Archive` folder when
  announced (RFC 6154), else an existing "Archive" or "Archives", else
  "Archives", created at the first Ranger. The account's settings say
  where ("Ranger met dans : Archives"); `archive-folder` keeps it.

### When the phone acts meanwhile (S29)

Deltas compose: the phone's archive and our read both stand. The
intent wins on the attribute it touches, the server on every other
(SYNC-40). Cases the tests hold:

| Meanwhile, elsewhere | Our record |
|---|---|
| archived, labelled, starred | applied on its own attribute; theirs kept |
| read while our "Non lu" waits | ours applies: the latest intent on that attribute |
| the message gone from `\All` (trashed, deleted) or from INBOX (moved, plain IMAP) | that target is **moot**: nothing to do, logged, not an error (SYNC-05) |
| a Plus tard label removed (dealt with on the phone) | the return does nothing (section 8) |
| put back in the inbox while ours archives | ours applies after it: archived. Then the undo would put it back, which is also what the phone wanted |

**Undo restores only what the gesture changed and only where it
changed it** (foundations): before sending an undo, the sender reads
the targets' current state; a target whose attribute is no longer what
our gesture set is left alone. The `STORE` carries `UNCHANGEDSINCE` the
MODSEQ just read; on `[MODIFIED]` it reads again and decides again,
once (SYNC-40). The return from Plus tard does the same.

## 3. The journal: states and replay

Sprint 2's journal, extended (migration 0007).

**A record's state** (an enum): `recorded` → `waiting` → `sending` →
`done`; or `checking` (an outcome the client could not see: the server
is read before anything is sent again); or `refused` (some target
refused, with the server's words); or `cancelled` (undone before it
was sent: nothing reached the server); or `undone` (a later record put
it back). **A target's state**: `waiting`, `done`, `moot`, `refused`.
A record is `done` when every target is `done` or `moot`.

**The sender**, one per account, in `owl-sync`:

1. **In order.** Records leave in the order they were made, one at a
   time per account, so a message's gestures apply in sequence
   (SYNC-41). A record and its undo both still waiting cancel each
   other (foundations); nothing else is merged.
2. **Where.** On the *watch* connection: `DONE`, the gesture, back to
   `IDLE`, so a gesture never waits for a copy batch; on an on-demand
   account, on the one connection it opens. Still at most two
   connections per account (SYNC-51). Budget: online, a gesture reaches
   the server within 3 s of the click.
3. **How.** `SELECT` the mailbox (read-write: `STORE` needs it), the
   commands in chunks of 500 UIDs, `UNSELECT` after; **never `CLOSE`**,
   never a bare `EXPUNGE` (SYNC-03). `STORE` without `.SILENT`: the
   server's untagged `FETCH` answers (flags, labels, MODSEQ) are written
   to the store as the server's word in the transaction that marks the
   targets done, so the window never shows an old state between the
   answer and the next catch-up (foundations' rule 9). The checkpoints
   do not move: the catch-up still reads those messages.
4. **At most one command in flight per record** (SYNC-14).

**Outcomes** (SYNC-05, SYNC-52's error classes):

| What the server does | The record |
|---|---|
| `OK` | the targets `done` |
| a target missing where it must be | `moot` |
| no network, `Retry`, `Limited` | `waiting`, sent again with the account's backoff; the account's state says why |
| `Reauth` | `waiting` until the account is signed in again (S4) |
| `NO` for some targets | those `refused`, with the server's words; the rest done. Shown in place (section 4) |
| the connection cut after sending, before the tagged answer | `checking`: at the next connection, the targets' flags and labels (or, for a move, the destination by `X-GM-MSGID`, or by `COPYUID`'s UIDs) are read; applied is `done`, not applied is sent again. Three rounds without an answer: `refused`, "hocus-owl n'a pas pu savoir si <Gmail> l'a fait" |

**After a crash** (S30): Sprint 2's recovery applies `recorded`
records; every record left `sending` becomes `checking` and is settled
as above, then its remaining steps run. A batch ends done in full,
never half, never twice.

**Agents' records** are checked when recorded (Sprint 2: the account's
"do" right, 200 conversations a call, 600 gestures a minute per agent)
and, from this sprint, refused on a conversation set apart for agents
(section 10). **"Tout couper"** (the kill switch) also cancels every
agent's record not yet sent; so does taking a right back in one account
("do" from "tidy" back to "read", or "read" to nothing), for that account.

Records are kept for diagnosis and never shown as a list (needs §6.2);
Sprint 8 prunes them 30 days after they end, keeping every record still
needed ([daily-use](daily-use.md) section 11).

## 4. What the window shows, in place

Readers show the store with the records not yet done applied on top
(foundations' rule 9, Sprint 2's view): a gesture shows the moment it is
recorded, online or not.

- **Waiting** (offline, signed out, limited): the row's time is
  preceded by a small clock, "en attente" for screen readers; the
  account's banner (Sprint 5's offline and sign-in banners) adds "<n>
  gestes attendent ici et partiront au retour du réseau" (or "…après la
  reconnexion"). Back online, a toast: "Réseau revenu : <n> gestes faits
  sur <Gmail>".
- **Refused**: the row gets the chip "pas fait sur <Gmail>"; the reader
  a line "<Gmail> a refusé : <ses mots>" with "Réessayer" (`retry`) and
  "Laisser" (`drop`: the record ends refused, and the server's state
  shows again).
- **Checking**: nothing particular; it ends in a few seconds.

"Gmail" is said only for a Gmail account, else "le serveur" (Sprint 5's
rule).

**A conversation half in the Trash** (a reply arrived after the user
trashed it; section 11, item 6) is shown by its mail out of the Trash
in every list and search, and by its mail in the Trash in Corbeille and
`in:trash`. Its row says, in each, what the mail of that side says:
unread, in the inbox, waiting, refused. Never "in the Trash" in the
inbox. **A conversation half in Spam** (a reply arrived after the user
reported it; #278; spam.md, section 3) likewise: shown by its mail out
of Spam everywhere but Spam and `in:spam`, never "in Spam" in the
inbox.

## 5. Undo and toasts

**The toast**: one at a time, at the bottom of the list, 10 seconds, a
countdown line; what happened in words and "Annuler" with `z`. A newer
gesture replaces it.

| Gesture | Toast |
|---|---|
| Ranger | "« <objet> » lue et rangée" · "<n> conversations lues et rangées" |
| Lu, Non lu | "Lue" · "<n> conversations lues" · "Non lu, gardé en haut" |
| Plus tard | "Revient demain 9:00" · "<n> conversations : reviennent lun. 30 nov., 9:00" |
| Remettre dans la boîte | "Remise dans la boîte" |
| Corbeille | "« <objet> » mise à la corbeille" · "<n> conversations à la corbeille" |
| Remettre | "Sortie de la corbeille" · "<n> conversations sorties de la corbeille" |
| An agent's | "<agent> a rangé 4 conversations" · "<agent> a mis « <objet> » à plus tard : revient demain 9:00" |
| Offline | the same, and "Ici seulement pour l'instant : partira sur <Gmail> au retour du réseau" |
| After Annuler | "Annulé : <what>", without Annuler |

An agent's toast shows when the window is open and its account
current; it names the agent as it connected (`--agent NAME`), never
"ton assistante": hocus-owl knows the name, not who is behind it. The
mockup's line "Par MCP, comme si tu l'avais fait…" is not built (no
filler).

**Annuler and `z`** undo the account's most recent record not undone,
whoever made it, skipping openings and returns: **at any time, one per
press** (Sprint 2's rule, confirmed; within 30 days once Sprint 8 prunes
ended records, [daily-use](daily-use.md) section 11), the toast saying what was undone
("Annulé : 4 conversations rangées par secretaire"), so nothing is
undone blind. A record still
waiting is cancelled; one sent is reversed as section 2 says. Undo is
itself a record, which Annuler never picks (no redo).

## 6. Checkboxes, the batch bar, keys

- **Checkboxes** on every row of a list (the inbox, Plus tard, Tout le
  courrier, search results), shown on hover and on every row once one
  is checked. `x` checks the current row; Shift+click checks a range.
  A fold has no checkbox (it has its own "Ranger").
- **"Tout cocher"** in the list's head: every conversation of the list,
  off-screen ones included, folded mail excepted; in search results,
  every result of every page (the count is the search's). Pressed
  again: "Tout décocher". At most 10,000 conversations a gesture: past
  it, the head says "les 10 000 plus récentes".
- **The batch bar**, above the list while something is checked: "<n>
  cochées" · **Ranger** `e` · **Lu** `⇧I` · **Plus tard** `b` ·
  **Corbeille** `#` · **Décocher**. In "Plus tard" and in search
  results, "Remettre dans la boîte" replaces "Ranger" for
  conversations out of the inbox. The bar acts on the checked
  conversations; without any, keys act on the open one.
- **A row's hover**: Ranger (or Remettre dans la boîte), Plus
  tard, Lu or Non lu. **The reader's toolbar**: Plus tard `b`, Ranger
  `e` (or Remettre dans la boîte), Non lu `⇧U`, Corbeille `#` (#241,
  2026-12-17; the mockup's S53: the conversation open, with no sheet,
  section 11), Spam `!` (spam.md, section 5), then Pas pour les
  agents. The six hold on one line in a 1280 px window (decided
  2026-12-17: no room between the buttons and 10 px of margin a side
  in each, where the mockup has 2 and 12). Where the window is
  narrower (in French, under about 1256 px) the bar wraps: Pas pour
  les agents goes on a second line, its separator with it. A row's
  hover has no Corbeille.
- **On a conversation in the Trash** (in Corbeille, section 11, or a
  result of `in:trash`): "Remettre" `#` alone, on the row's hover, in
  the reader's toolbar (then Pas pour les agents) and in the batch bar
  (then "Décocher"). No other gesture shows there, and the other
  triage keys (`e`, `⇧I`, `⇧U`, `b`, `!`) do nothing. A conversation
  half in the Trash is "in the Trash" there only: in the inbox and
  every other list it offers what every conversation does, `#`
  included, for its mail out of the Trash (#276; section 11, item 6).
  A conversation half in Spam likewise offers, out of Spam, what every
  conversation does, for its mail out of Spam, and in Spam what Spam
  offers (#278; spam.md, section 5).
- **A key over the rows checked does what the batch bar offers**, and
  on the conversation open what the reader's toolbar offers, nothing
  more: in Spam, whose bar has neither, `#` opens no sheet and `b` no
  picker (#278).
- **After a gesture on the open conversation**, the reader opens the
  next one down the list (the previous at its end), as the mockup does;
  that one stays unread until it is the user's (section 2).
- **Keys** (Gmail's): `x`, `e`, `⇧I`, `⇧U`, `b` (then `1`–`4` in the
  picker; in its chooser, the arrows, the hour's digits and `↵`:
  section 8, #129), `#` (the conversation open, with no sheet; those
  checked, once the sheet asked; in the Trash, "Remettre", with no
  sheet), `z`, `* a` (tout cocher), `* n` (tout décocher). They join
  the `?` sheet under "Trier". Sprint 7's `r a f c` still do nothing.

## 7. Folds

**"Ranger" on a fold** reads and archives, in one record, the
conversations the fold lists at that moment: the window sends their
ids, never "the fold", so mail arriving between the frame and the click
is not archived unseen. The fold leaves; one toast, one undo (S8).

**The fold's line stays generic.** The title is Sprint 5's (the
`List-Id`'s phrase, else the sender's display name, else the address);
under it, the list's id (or the sender's address), and, only when an
agent has put labels on some of the fold's mails, **those labels'
names, counted** ("revue demandée 3 · CI rouge 2"). Their text is the agent's
own; hocus-owl hard-codes no kind and adds no note of its own; without
labels, nothing more is shown. Labels set by the user or Gmail's
system labels are not counted: only those an agent's record set, as
the journal knows them, while they are still on the mail. No per-fold
note exists.

## 8. Plus tard

**The picker** (`b`, the row's and the reader's clock, the batch bar),
**amended for #129** (2026-11-24; Sprint 6 shipped "Choisir une date…",
a day at 9:00 only): `1` "Ce soir" 18:00 (before 17:00 only), `2`
"Demain matin" 9:00, `3` "La semaine prochaine" Monday 9:00, each with
its date in words, and `4` **"Choisir le jour et l'heure…"**. The keys
are fixed: after 17:00, "Ce soir" is absent and `1` does nothing, so
`4` is always the chooser (the maintainer's choice, 2026-11-24; Sprint 6
numbers the lines in order). No date is read from booking data: the chooser covers S13.
Its foot says the one fact the user must know: "Revient quand hocus-owl
tourne ; si l'ordinateur est éteint à l'heure dite, au démarrage
suivant, marqué en retard" (SYNC-35).

**The chooser** (#129) replaces the list in the same popover, as the
mockup's "Au Sprint 7" view draws it: a month calendar, a row of hours,
one button.

- **The day**: today is selected when it opens (ringed as today);
  days before today are greyed; any day up to five years ahead. A click
  selects a day; `←` `→` move a day, `↑` `↓` a week, `Page↑` `Page↓` a
  month, the calendar's month following.
- **The hour**: a field, focused when the chooser opens, its
  placeholder "9:00": empty means 9:00. It takes `14`, `14:30`, `14h30`,
  `1430`, `9`: 0:00 to 23:59, to the minute. Beside it, **9:00, 12:00,
  14:00, 18:00**: a click on one acts at once, with the day selected.
- **The button** says the result before anything is done: "Revient
  aujourd'hui 14:00", "Revient demain 18:00", "Revient lun. 30 nov.,
  9:00"; `↵` or a click acts. What is not an hour ("25", "14:75") greys
  it, saying "Une heure de 0:00 à 23:59".
- **A time already past today** (today selected, an hour not after the
  current minute) means **that hour tomorrow**: the button reads
  "Revient demain 8:00" before `↵`, so nothing happens that the user
  has not read. On any later day, every hour is to come.
- `Échap` closes the popover; nothing is done.

So "today at 14:00" is `b 4 1 4 ↵` and "tomorrow at 18:00" `b 4 → 1 8
↵`. The keys join the `?` sheet ("b 4"). Screen readers get the calendar
as a grid, each day named in full ("jeudi 26 novembre, aujourd'hui"),
and the button's words. **Nothing else changes**: the label names the
chosen day (`Plus tard/<date>`, the local date), the hour and minute stay
in the store, the clock checked every minute brings it back within the
minute; a label of that form set elsewhere still comes back that day at
9:00; the toast says the time ("Revient aujourd'hui 14:00"); agents'
`later` already takes a date and a time (section 10).

**On the server** (needs §3: the phone and a reinstall must see it;
SYNC-35): the conversation leaves the inbox and its messages that were
in the inbox carry **one label per day, `Plus tard/<date>`** (the
mockup's; named in the account's language at first use, `Later/<date>`
in English, kept per account, both recognised): a Gmail label, a folder
on a plain server (with its own hierarchy delimiter). The time of day is
kept in the store; **the date is the server's**. A label of that form
that hocus-owl did not set (another computer, a reinstall, the user on
the phone) is honoured: it comes back that day at 9:00. On Gmail the
`STORE` creates a missing label [?: else `CREATE` first; checked on the
test account].

**The return** (a record of origin `later`, which `z` skips): at the
due time, if the label is still there, the conversation gets `\Inbox`
back, its newest message loses `\Seen` (S12: back unread), the label
goes (`UNCHANGEDSINCE`, as undo, section 2); on a plain server `UID
MOVE` back to INBOX. If the label is gone, nothing (the phone dealt
with it). Idempotent: two computers, or a crash mid-return, give one
effect and no flapping (SYNC-35).

- **When**: due times are wall-clock instants (UTC in the store), what
  the user chose; the clock is checked every minute, at start and on
  resume from suspend. **At start**, before anything else is sent,
  every overdue return runs; one more than 10 minutes after its time is
  **late** (S13). Late means hocus-owl missed the time (off or asleep):
  a day's label set elsewhere after its 9:00 comes back at the next look
  as plain "revenu" (the maintainer, 2026-11-23).
- **In the window**: back at the top of the inbox until opened or
  archived, unread, chip **"revenu"** with "prévu 9:00", or **"revenu
  en retard"** with "prévu jeu. 26 nov., 9:00 ; l'ordinateur était
  éteint". The mockup's banner on a late return is not built: the row
  says it (choice to confirm).
- **On the phone** it is back in the inbox, unread, **at its own date**,
  not at the top: IMAP cannot move it up (a limit, said here so nobody
  is surprised).
- **"Plus tard" in the sidebar** (between the inbox and Envoyés), with
  its count: the conversations by due time, each "revient demain 9:00";
  their rows offer "Remettre dans la boîte" (which removes the label)
  and Plus tard again (which replaces it).
- **Snoozing again, or from outside the inbox** (Tout le courrier, a
  search): the label is set or replaced; at the return the conversation
  goes to the inbox.

**Gmail's own snooze (S15)**: through IMAP it is an archive, and its
return puts `\Inbox` back on the same `X-GM-MSGID` with a new INBOX UID
and the flags untouched (spike 6's snapshot of 22 November, 8:10, to be
written into its report). hocus-owl tells it from nothing else and does
not try: **any conversation without new mail that gets `\Inbox` back
from elsewhere** sorts at the time it came back, with the chip "de
retour dans la boîte" and "remis ailleurs ; hocus-owl n'y a pas
touché". No conflict: we hold no record on it. On Gmail only: on a plain
server a message the phone moves into INBOX is a new copy to the store,
and is not marked (accepted 2026-11-23).

**Cleanup**: on Gmail, a day's label **hocus-owl created** is removed
(`DELETE`) once its date is past and `STATUS` says it holds nothing,
just before: no mail is touched (section 12, "Safety"). On a plain
server, never: there a folder's `DELETE` deletes its mail, so empty
folders stay.

**Who brings mail back while the computer is off**: nobody, in v1. A
script in the user's own Google account is left for later (needs §5).

## 9. Important

The red dot, from this sprint: **written to you directly (Sprint 5), or
an agent's mark**. Nothing else: the user's own "always" and "never"
rules are dropped (the maintainer, 2026-11-22: "complexité inutile,
géré avec l'assistant"); finer importance is his assistant's, through
the mark. An important mail is never folded (Sprint 5), so a marked
automated mail leaves its fold.

- **The mark** is set by agents (`mark_important`), on the server
  (needs B1: "a label on the server"), so the phone and a reinstall
  keep it: **a hocus-owl label, `Marqué important`** (named in the
  account's language at first use, `Marked important` in English), on
  plain servers the keyword `$Important` (RFC 8457). Never Gmail's own
  "Important" (`\Important`), which Gmail sets by itself on much mail.
- **Removing it**: on a marked mail, the reason line ends with **"Pas
  important"**, the user's `unmark_important` gesture: the label goes,
  here and on the server, with its toast ("« <objet> » : pas
  important") and its undo, like any gesture. Removing the label on the
  phone does the same. A mail written to you directly has no such link:
  that fact is the mail's.
- **The reason line** (Sprint 5's), the first that holds: "Important :
  <Gérard> t'écrit directement" · "marqué important par <agent>" when
  this computer's journal holds the agent's record, else "marqué
  important (libellé « … »)": hocus-owl never says more of where a mark
  came from than it knows.
- **A suspect mail is never important**, even marked (Sprint 5's rule;
  the maintainer, 2026-11-23): an agent fooled by a phishing mail does
  not make it red. The tray counts by conversation, as rows show the dot:
  a new reply in a marked conversation counts red.
- The tray's dot and the inbox's count follow at once (Sprint 5's
  recount after a commit).

## 10. Agents' gestures through MCP

**The account's "do" right** appears in its settings, under "Ce qu'ils
peuvent faire": **"Lire seulement"** (a new account's) and **"Aussi
ranger, marquer lu, mettre à plus tard"** (`agents-do = "tidy"`), with
"Jamais : envoyer, supprimer. Aucun réglage ne le permet." "Aussi
préparer des brouillons" comes with Sprint 7, absent until then (not
greyed); `tidy` will include it then, as Sprint 2's order says (choice
to confirm). Shown only when agents may read the account.

**The tools**, beside Sprint 4's seven (a test holds the list to
exactly these sixteen):

| Tool | Arguments | Does, as the agent reads it |
|---|---|---|
| `mark_read`, `mark_unread` | `account`, `conversations` (1–200 ids) | Marks them read, or unread, as the user would. |
| `archive` | the same | Reads and archives them (the user's "Ranger"). |
| `move_to_inbox` | the same | Puts them back in the inbox, ending a "later". |
| `later` | the same, `until` (a local date, or date and time; at 9:00 when only a date) | Takes them out of the inbox until then; they come back unread. |
| `add_label`, `remove_label` | the same, `label` | A Gmail label. System labels (`\Inbox`, `\Trash`…), Gmail's own folders and hocus-owl's own labels are refused: other tools do those. |
| `mark_important`, `unmark_important` | the same | The red dot in hocus-owl (section 9). |

- **Each call is one record**, one undo, answered once recorded:
  `{"journal": 88, "state": "waiting"|"done", "conversations": 4,
  "messages": 9}`; it waits up to 5 s for the server, then answers
  with the state reached. `changes` (Sprint 4) shows the result like
  any change.
- **Refusals**, in words naming the setting (spike 11's form): *"In
  "Perso", the user allows agents to read only; tidying needs "Aussi
  ranger…" in the account's settings."* · *"This conversation is set
  apart for agents in Travail: it can be neither read nor tidied."* ·
  *"Labels exist on Gmail accounts only; Perso is on another server."*
  · *"\Trash is not a label agents may set: no tool deletes or
  trashes."* · *"until is in the past."* · Sprint 2's limits.
- **Set apart**: a conversation set apart for agents is refused for
  every gesture, so a stub found by `from:` cannot be tidied blind
  (choice to confirm).
- **Never**: no tool sends, deletes, trashes, empties, changes a
  setting. `Trash` is a kind an agent's record cannot hold
  (`owl-types`), as Sprint 2 made sending and deleting impossible to
  record.
- **The server's instructions** gain: *"The tidying tools act as the
  user's own gestures: the window and the phone follow, and the user
  can undo them."*

## 11. The Trash

**Only the user's own gesture** (needs §6.3): from the batch bar
("Corbeille", `#`), typically after a search and "Tout cocher", or on
the one conversation open in the reader ("Corbeille" in its bar, or `#`
with nothing checked).

1. **A sheet asks for the conversations checked**, with the count, were
   it one. **The conversation open goes with no sheet** (#241,
   2026-12-17; the mockup's S53), as "Signaler comme spam" does: the
   same gesture and journal record, the toast "« <objet> » mise à la
   corbeille" with "Annuler", `z`, and the next one opens (section 6).
   Its button and its key are absent where the server has no Trash
   (item 2: a plain server without UIDPLUS or a `\Trash` mailbox) and
   on a conversation in Spam. The sheet: "Mettre <n> conversations à la
   corbeille ?" — "Elles quittent ta boîte et tes recherches, ici et sur
   <Gmail>. Elles restent 30 jours dans la corbeille, puis Gmail les
   supprime : d'ici là, « Remettre » les rend. Ta copie les garde
   aussi longtemps qu'elles y sont." (Gmail; on a plain
   server, "dans la corbeille du serveur", without a number of days).
   "Annuler" (default), "Mettre à la corbeille".
2. **On Gmail**: every message of each conversation, `UID MOVE` from
   `\All` to `\Trash`; `COPYUID` gives their Trash UIDs. Gmail takes `\Inbox`
   away and keeps the other labels in the Trash (spike 6); the record
   keeps them all the same (SYNC-03).
   **Never `\Deleted`, never `EXPUNGE`**, never a command in `\Trash`
   but the move out. **On a plain server**: `UID MOVE` to `\Trash`; a
   server without a `\Trash` mailbox gets no Corbeille (absent).
3. **Undo** (the toast, `z`, or later "Remettre" in Corbeille or on a
   row found with `in:trash`): `UID MOVE` out of `\Trash` (on Gmail to
   INBOX when it was in the inbox, else to `\All` [?: Gmail's answer to
   a move into All Mail, checked on the test account first]), then its
   labels back
   (`+X-GM-LABELS`); its `X-GM-MSGID` is read again from `COPYUID`'s
   UID (the catalogue's open question 3: does it survive?).
4. **hocus-owl never empties the Trash** and never deletes from it.
   **When the server purges a mail the user himself put in the Trash**
   (Gmail after its 30 days), its local copy is erased too: the one
   narrow exception to "absence is never deletion", section 12,
   "Safety"; the sheet's last sentence says it.
5. **Corbeille, the place** (#240, 2026-12-17; the mockup's S52): in
   the sidebar's places before "Spam", with the bin's icon and **no
   count**, where the Trash's gesture is offered (Gmail; a plain server
   with UIDPLUS and a `\Trash` mailbox, else no entry); `g #` goes to
   it (window-reading.md, section 12). Its list is built as Spam's
   (spam.md, section 3): the conversations with a
   message in `\Trash` and those a `trash` of the user's waits to move
   there, newest first, under day headers, no folds, checkboxes and
   "Tout cocher"; the head says "Corbeille" and the account's name,
   nothing under it, no banner. A conversation there offers
   **"Remettre"** (`untrash`: item 3, a journal record as every gesture,
   its toast, Annuler and `z`) by the row's hover, the reader's toolbar,
   the batch bar and `#`, **and nothing else**: nothing there deletes,
   empties, archives, sets aside, marks or reports (item 4, needs
   §6.3). After "Remettre" on the open conversation, the next one down
   opens, as after every gesture that leaves a list (section 6).
6. **A conversation half in the Trash** (#276, 2026-12-17): some of its
   mail in `\Trash`, some out of it, as when a reply arrives after the
   user trashed it. Lists and searches hold it message by message, as
   they always did: Corbeille and `in:trash` by its mail in the Trash,
   the inbox and every other list or search by its other mail. **Its
   row is its side's**: the side of the mail that shows it, and the
   reader's bar the side of the mail it was opened on.
   - **Out of the Trash** it offers what every conversation does
     (section 6), and each gesture acts on its mail out of the Trash
     only, as section 2's kinds always chose: "Corbeille" moves the
     reply, and the mail already in the Trash is not in its record;
     "Ranger", "Plus tard", "Lu", "Non lu" and "Spam" likewise.
   - **In Corbeille** and in `in:trash` it offers "Remettre" and
     nothing else (item 5), which acts on its mail in the Trash only.
   - **A record names the mail its gesture changed and no other**, so
     Annuler puts back exactly that: after "Corbeille" from the inbox,
     the reply is back in the inbox and the older mail stays in the
     Trash; after "Remettre", the mail it took out goes back in.
   - A result of `in:anywhere` is of the side of the newest mail the
     search found in it.
   - The reader still shows every mail of the conversation, whichever
     side it was opened from [?: whether the mail in the Trash should
     be left out or marked there].
   - **A conversation half in Spam** is two rows' the same way (#278,
     2026-12-19; spam.md, section 3): Spam and `in:spam` by its mail in
     Spam, with Spam's gestures; everywhere else by its other mail,
     with every gesture, each acting on its mail out of Spam.

## 12. The background process's side

**The gesture session** (`owl-imap`): a second, closed list of methods,
used only by the sender, with **its own wire guard** in every build,
which reads arguments as well as verbs. It lets through Sprint 3's
reading verbs and only:

| Verb | Only when |
|---|---|
| `SELECT`, `UNSELECT` | any synced mailbox; never `CLOSE` |
| `UID STORE` | items `+FLAGS`, `-FLAGS`, `+X-GM-LABELS`, `-X-GM-LABELS` (never the bare forms, which replace: SYNC-40), optionally `(UNCHANGEDSINCE n)`; `\Deleted` only on a plain server, inside a move without MOVE (below); never `\Deleted` on Gmail |
| `UID MOVE` | to INBOX, `\All`, `\Trash`, the archive folder, a Plus tard folder; on a plain server, out of `\Trash` (selected) also to a listed folder, `\Sent` or `\Archive`: back where the Trash took it from (section 11) |
| `UID COPY`, `UID EXPUNGE` | plain servers without MOVE only, for one move: copy, check `COPYUID`, `+FLAGS (\Deleted)`, `UID EXPUNGE` of exactly those UIDs (SYNC-04) |
| `CREATE` | a Plus tard folder, the archive folder, the mark's label: names hocus-owl owns |
| `DELETE` | Gmail only: a `Plus tard/<date>` label hocus-owl created, its date past, `STATUS` 0 just before |

Anything else (`EXPUNGE`, `CLOSE`, `APPEND`, another `DELETE`, `RENAME`, a
`STORE` of another form, a `MOVE` elsewhere) is not written, the account
goes to `error` as Sprint 3's guard does, and `status --wire` counts it.
**Moving gestures need UIDPLUS** (Gmail and Dovecot have it): on a
server without it, Ranger, Plus tard and Corbeille are absent for that
account and its settings say why (choice to confirm). The watch
connection uses this guard; the copy's connection keeps Sprint 3's.

### Safety: the two deletions, and nothing else

The hard rules stand (needs §6, `CLAUDE.md`): never delete mail on a
server, never empty a folder, never send without the user's gesture,
agents never send nor delete. This sprint allows exactly two deletions,
both narrow:

1. **On the server: an empty Plus tard label on Gmail** (section 8):
   only a label hocus-owl created (the store remembers which), its date
   past, `STATUS` 0 just before. It deletes no mail: a Gmail label is
   not mail. Never on a plain server, where a folder's `DELETE` deletes
   its mail.
2. **On this computer: a mail the user trashed and the server purged**
   (section 11). **"Absence on a server is never a deletion here"
   keeps holding for everything else.** The local copy of a message is
   erased (its rows, its index entry, its blob once no other row names
   it) only when both hold: **its last journaled gesture is the user's
   own `trash`** (not undone, not followed by any gesture, and not an
   agent's: agents cannot trash), and a complete enumeration of
   `\Trash` (and of `\All` on Gmail; of every synced mailbox elsewhere)
   ended by a tagged OK finds it nowhere. Any other absence — expunged
   on the phone, trashed on the phone or in the web page, trashed here
   then put back and deleted elsewhere, gone for a reason nobody told —
   leaves the message kept and marked `deleted_on_server` (SYNC-01,
   CONT-31), as before.

**The link** stays protocol 1: additions only.

| Request or event | What it does |
|---|---|
| `gesture` | gains `conversations` (ids; `messages` stays), and per kind `until`, `label`; kinds `trash`, `untrash` (refused on an `mcp` connection) |
| `opened {account, conversation}` | marks it read by opening (section 2); ends "en haut" and "revenu" |
| `undo {account}` | Sprint 2's; answers what was undone, in words |
| `retry {account, record}`, `drop {account, record}` | a refused record sent again, or left |
| `set_account` | gains `agents_do` and `archive_folder` |
| event `gesture {account, record, kind, who, conversations, state, done, moot, refused, words}` | at each state change: the toasts, the in-place states, an agent's toast |

**Configuration**, per account, in `defaults.toml`: `archive-folder =
""` (plain servers:
section 2), `later-label` and `important-label` (the names chosen at
first use, sections 8 and 9). `agents-do` (Sprint 2) is now
honoured.

## 13. The store: migration 0007

Under Sprint 2's rules (only adds, every row kept, tested with rows):

- **`journal` rebuilt** by SQLite's documented procedure (as 0002 did
  `messages`) to widen its checks: states `checking` and `cancelled`,
  origin `later`; new columns `undoable` (0 for openings and returns)
  and `words` (the refusal, in the server's words).
- **`journal_targets`**: (record, message by stable identity, the
  attributes touched as they were, state, the UID and mailbox it was
  sent to, the MODSEQ answered, words). The JSON `targets` and `undo` of
  older records stay and are read as before.
- **`later`**: (conversation by stable identity, due instant UTC, label,
  the record that set it, `late`); **`own_labels`**: the labels and
  folders hocus-owl created (the only ones it may ever remove).
- **Erasing a message** (section 12, "Safety", case 2): a store call,
  in one transaction (its rows, its index entry, the blob swept once no
  row names it), that refuses unless the journal shows the user's own
  `trash` as its last gesture.
- **`conversation_marks`**: (conversation, `on_top_since`, `back_at`,
  `back_planned`, `back_late`, `back_elsewhere`), the local marks the
  rows show.
- `mailboxes` gains `writable` (the server's `PERMANENTFLAGS`) and the
  `\Archive` role; `meta` gains the server's MOVE and UIDPLUS as last
  seen.

## 14. Tests

Logic headless; the look is the maintainer's, on screenshots. Each new
test runs 20 times in a row under load before its merge.

**The bench grows**: the Gmail layer in the fault proxy (Sprint 3)
translates `UID STORE ±X-GM-LABELS` on `\All` UIDs into Dovecot's
keywords and moves (`\Inbox` is a message's place in INBOX), a `UID
MOVE` into `\Trash` taking `\Inbox` away and keeping the other labels as
Gmail does, and carries
`UNCHANGEDSINCE` and `[MODIFIED]`; "the phone" (doveadm) acts between
two commands of a gesture, at the proxy's signal.

| Pitfall or scenario | Test |
|---|---|
| The guard | each refused form (bare `EXPUNGE`, `CLOSE`, `STORE FLAGS (…)`, `\Deleted` on Gmail, `DELETE`, `APPEND`, a `MOVE` elsewhere, lowercase and around literals) never written; the copy's connection still refuses every changing verb |
| SYNC-03, CONT-31 | archive on Gmail: only `-X-GM-LABELS (\Inbox)` and `+FLAGS (\Seen)`, labels kept; trash: one `UID MOVE` to `\Trash`, no `EXPUNGE` or `CLOSE` anywhere in the proxy's record; undo restores the labels |
| SYNC-04 | a plain server without MOVE: the copy answered, then the connection cut before the `STORE`: resumed at "check the destination", nothing lost or doubled |
| SYNC-05 | ten archived offline; meanwhile the phone expunges two, and the proxy answers `NO` to the seventh: 7 done, 2 moot, 1 refused and shown, "Réessayer" works |
| SYNC-06, S30 | a kill at each step of Ranger, Plus tard, the Trash and an undo, and between two chunks of 500: at the next start each ends done once |
| SYNC-14 | the proxy cuts after the server answered a `UID STORE`, then a `UID MOVE`: `checking`, the server read, no second command |
| SYNC-34 | a conversation of three in the inbox archived: all three lose `\Inbox`; a fourth arrives: back in the inbox, only the fourth with `\Inbox` |
| SYNC-35, S12, S13 | Plus tard to T on a test clock; the daemon stopped before T and started at T+2 h: back once, `late`, at the top, unread; two daemons on two stores of one Dovecot account: one effect, no flapping; the label removed by the phone: nothing comes back |
| SYNC-40, S29 | our "Lu" waiting while the phone archives, stars and labels: all stand; an undo after the phone put the mail back: nothing taken from the phone |
| SYNC-41 | offline: archive, undo, archive again, Plus tard on one conversation: one final state, sent with the UIDs of the moment |
| Safety, case 1 | a past, empty `Plus tard/<date>` label hocus-owl created: one `DELETE` after `STATUS` 0; one holding a mail, one of today, one it did not create, any folder on Dovecot: never deleted |
| Safety, case 2 | the user trashes a conversation and the Gmail layer then purges it from `\Trash`: its rows, index entry and blob gone; **a mail missing without that gesture is kept**: expunged by the phone, trashed by the phone, trashed here then "Remettre" then deleted elsewhere, trashed here while an enumeration is cut: each stays, `deleted_on_server`, found by search |
| Folds | an agent's labels on three of a fold's mails counted on its line; the user's labels and Gmail's not counted; no labels, no line beyond the source |
| S15 | an old conversation gets `\Inbox` back from the phone: "de retour dans la boîte", sorted at that time, no record |
| S27, S28 | ten checked, `e`: the proxy sees the commands within 3 s; `z`: all ten back, unread ones unread; an hour and two other gestures later, `z` three times undoes them newest first, each toast naming what |
| Rights | an agent without `tidy`, on a set-apart conversation, with 201 conversations, at 601 gestures a minute: refused in words; an agent's `trash` cannot be recorded; "Tout couper" cancels an agent's waiting records |
| MCP | exactly sixteen tools; each tidying tool's answer and refusal through rmcp's child-process client; an agent's gesture shows the `gesture` event with its name |
| Store | 0007 on a version-6 store with rows and Sprint 2 records: every row kept, old records still undoable |
| Window (simulator, a seeded store, a fake link) | checkboxes, Shift range, Tout cocher in the inbox and in a search of three pages, the batch bar, every key; the toast, its countdown, Annuler and `z`; opening sends `opened`; the picker's dates under a fixed clock; the Trash sheet's count; Corbeille's place (`trash::`: before Spam, never counted, absent on a plain server without `\Trash`; "Remettre" by its four ways and `z`; nothing else offered there; a conversation half in the Trash, with every gesture in the inbox and "Remettre" alone in Corbeille; one half in Spam, with every gesture in the inbox and Spam's in Spam, where `#` and `b` over the rows checked do nothing); refused and waiting states in place; the reason lines; "Pas important" sending `unmark_important` |

**On the Gmail test account, on purpose only** (`gmail::`, ignored,
the `hocus-owl-test-account` label checked first): each gesture,
then read back from a second connection; a conversation's messages all
archived; mark unread's effect on the conversation in Gmail's web page
[?: does the newest message suffice]; the Plus tard label created and,
two minutes later, the return; the mark's label; the Trash and its undo
(labels back, `X-GM-MSGID` kept or re-read); `UNCHANGEDSINCE` accepted;
the helper archiving as "the phone" while we mark read; a past, empty
Plus tard label removed; the wire's counts (`status --wire`) free of
`EXPUNGE` and `CLOSE`. The helper plays the phone and may write to the
test account; nothing else does. (Gmail's 30-day purge cannot be waited
for: case 2 of "Safety" is proven on the bench.)

## 15. The mockup: what its "Au Sprint 6" view adds

The approved mockup's full view shows triage with writing and
notifications around it. Before tickets, its new **"Au Sprint 6"** view
shows Sprint 5 plus this spec, and changes:

- **Absent**: Nouveau message, Brouillons, Répondre and the composer,
  the outbox, bubbles and quiet hours (Sprints 7, 8).
- **"Ce qu'ils peuvent faire"**: "Lire seulement" and "Aussi ranger…"
  only; the drafts choice absent.
- **The account's settings** gain, for a plain server, where "Ranger"
  puts mail. No importance rules.
- **The reason line** of a marked mail ends with "Pas important"; no
  "Toujours important" / "Jamais important" under the subject.
- **The Plus tard picker** without "Dans 2 minutes" nor "La veille du
  concert".
- **The reason line** of a mark: "marqué important par secretaire", or
  "(libellé « … »)" when only the label is known.
- **An agent's toast** without its explaining line.
- **In place**: the waiting clock on a row, the banners' "<n> gestes
  attendent ici", the refused chip and the reader's "Réessayer".
- **A late return** said on its row, without the banner; **after a
  crash** no "Tout est en ordre" banner: only what needs the user.
- **The fold's line**: the source, and an agent's labels counted when
  there are any (no "comptées par sorte").
- **S28's words**: `z` undoes at any time, one gesture per press.
- **The phone panel's labels**: `Plus tard/<date>` per day, `Marqué
  important`.
- The keys sheet: `#`, `* a`, `* n`.

## 16. The path to real mail

1. **The test account**, by hand in the window: every gesture, undo,
   offline and back, Plus tard with a near time, the Trash and
   "Remettre"; Gmail's web page and the phone checked each time. Then
   the secretary with `tidy` on it.
2. **One real account**, by hand, for a few days; then `tidy` for the
   secretary there, the others one at a time, when he chooses.
3. The acceptance steps, in French, in `docs/acceptance/sprint-6.md`.

## 17. Left for later

| What | When |
|---|---|
| The composer, drafts, agents' drafts, "Aussi préparer des brouillons" | Sprint 7 |
| Notifications' "Plus tard" and "Ranger" buttons, quiet hours | Sprint 8: [daily-use](daily-use.md) section 1; quiet hours dropped (2026-11-25) |
| Pruning the journal and the change feed | Sprint 8: [daily-use](daily-use.md) section 11 |
| A script in the user's Google account bringing Plus tard back while the computer is off (needs §5) | when asked |
| Labels for the user in the window (he does not use them); labels on plain servers (keywords) | when asked |
| "Ce qui attend" (the inbox stays by date) | when asked |
| A date read from booking data for Plus tard ("La veille du concert") | when asked |
| Spam: a sidebar entry, "Signaler comme spam" and "Pas un spam" | [spam.md](spam.md) (#223, 2026-12-08: the user's own gestures, as the Trash) |
| "Supprimer définitivement", emptying anything, Spam included | never (needs §6.3) |

## Choices, confirmed

The maintainer's answers of 2026-11-22.

1. **Plus tard**: one label per day (`Plus tard/<date>`); hocus-owl deletes a label it created once its date is past and it is empty, on Gmail only; never a folder on a plain server.
2. **Ranger on a plain server** without an announced archive: `\Archive`, else an existing "Archive" or "Archives", else "Archives" created at the first Ranger; the account's settings say where.
3. **Undo**: `z` undoes the account's last gesture not yet undone, at any time, one per press (within 30 days since Sprint 8 prunes ended records: daily-use.md, section 11); the toast says what was undone (as foundations built it).
4. **A fold's line stays generic**: the source's name or address; and, when an agent has labelled some of its mails, those labels' names, counted, in the agent's own words. Nothing hard-coded, nothing without labels, no per-fold note.
5. **An agent's important mark**: a hocus-owl label, `Marqué important` in the account's language (`$Important` on plain servers); the same language rule names `Plus tard/…`.
6. **Trash**: when the server purges a mail the user himself put in the Trash, its local copy is erased too; the narrow exception of section 12's "Safety", every other absence still deleting nothing.
7. **No "Ce qui attend"** in Sprint 6: the inbox stays by date.
8. **No "La veille du concert"**: "Choisir une date…" covers S13.
9. **"Ranger" always reads and archives**, in the window and through MCP's `archive`; archiving without reading is not offered.
10. **Opening a conversation marks it read** at once, `j`/`k` included; `z` does not undo an opening. The one the window opens by itself after a gesture is read only once the user acts in it or stays on it 5 seconds (2026-12-17).
11. **"Non lu" keeps the conversation at the top** until it is opened or archived; the picker has no "Dans 2 minutes".
12. **No importance rules**: "Toujours important" and "Jamais important" are dropped ("complexité inutile, géré avec l'assistant"). Important = written to you directly, or an agent's `Marqué important`, which "Pas important" removes.

The maintainer's choices of 2026-11-24 (#129):

13. **The picker's chooser**: a calendar, four hours (9:00, 12:00, 14:00, 18:00) and a typed one; a time already past today means that hour tomorrow, the button saying so first.
14. **The picker's keys are fixed**: `4` is always the chooser; `1` does nothing after 17:00.

## Choices to confirm

1. A gesture acts on whole conversations, as the phone does; new mail in an archived conversation brings it back.
2. Plus tard's date lives on the server (the label), its hour on this computer; a label of that form set elsewhere comes back that day at 9:00.
3. A late return is said on its row ("revenu en retard", "prévu …"), without a banner; after a crash, no banner unless something needs the user.
4. Agents may not tidy a conversation set apart for them.
5. "Aussi ranger…" will include drafts once Sprint 7 brings them (Sprint 2's ordered rights).
6. "Tout couper" also cancels agents' gestures not yet sent.
7. On a server without UIDPLUS, Ranger, Plus tard and Corbeille are absent for that account; without `\Trash`, no Corbeille.
8. Labels through MCP exist on Gmail accounts only in Sprint 6.
9. Gestures go out on the watch connection (IDLE interrupted), so they never wait for the copy.
