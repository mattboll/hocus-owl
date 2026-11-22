# Sprint 6: the proposed tickets

From [triage.md](triage.md), in the order to build them. Each is one
agent's lot on a branch `<type>/<name>` from `sprint/6`, merged into it
once its tests pass (each new test 20 times in a row under load).
Sizes: S (an hour or two), M (half a day), L (a day). Written as issues
once the spec is approved and its questions answered (some tickets
change with the answers: noted where), and the mockup's "Au Sprint 6"
view done; built once Sprint 5 is on `main`. Every visible lot's merge
shows its screenshots beside the mockup's for the maintainer to judge.

Tickets 1, 2 and 3 need nothing of each other and can run side by
side; 4 needs 1, 2 and 3; 5 and 6 need 4; 7 needs 1 (its sending, 4);
8 needs 1; 9 needs 4 and 8; 10 needs 8; 11 needs 5, 6 and 10; 12 needs
7 and 10; 13 comes last.

## 1. Gestures in the store: kinds, targets, migration 0007

**What**: section 2's kinds and fields in `owl-types` (`conversations`,
`until`, `label`; `Trash` and `Untrash` as kinds an agent's record
cannot hold); migration 0007 (section 13: `journal` rebuilt with its
new states and origin, `journal_targets`, `later`,
`conversation_marks`, `mailboxes.writable` and `\Archive`, `meta`'s
capabilities); recording a conversation gesture as the messages it
touches with their attributes before; per-target outcomes; records not
undoable (openings, returns) skipped by undo; undo deciding from the
server's state given to it; the view with records applied (waiting,
sending, checking); the cancel of a record and its undo both waiting;
agents refused on set-apart conversations; the kill switch cancelling
agents' waiting records.
**Done when**: a version-6 store with rows and Sprint 2 records migrated,
every row kept, old records still undoable; each kind's targets and
before-state from a seeded store (a three-message conversation, a sent
reply in it); the view of each state; undo after a change elsewhere
touches only what is still ours; an agent's `trash` unrecordable; a
set-apart conversation refused to an agent, allowed to the user.
**Size**: L

## 2. The bench: the Gmail layer writes

**What**: the fault proxy's Gmail layer (copy.md section 13) translates
`UID STORE ±X-GM-LABELS` on `\All` UIDs into Dovecot keywords and moves
(`\Inbox` as the message's place in INBOX), `UID MOVE` into `\Trash`
stripping the labels as Gmail does and out of it, `UNCHANGEDSINCE` and
`[MODIFIED]`, `COPYUID` in Gmail's form; the proxy signals between two
commands of a gesture so "the phone" (doveadm) acts there; Dovecot set
up once without MOVE, once without UIDPLUS, for the plain-server cases.
**Done when**: the bench's own tests drive each translation with a raw
IMAP exchange and read the result back through Dovecot and through the
layer's `FETCH`; a phone action lands between two commands on cue.
**Size**: M

## 3. The gesture session and its guard

**What**: section 12 in `owl-imap`: the gesture session's closed
methods (`select`, `unselect`, `uid_store` of deltas with optional
`UNCHANGEDSINCE`, `uid_move`, `uid_copy` and `uid_expunge` for the
plain move without MOVE, `create` of names hocus-owl owns), its guard
reading verbs and arguments in every build, `status --wire` counting
changing verbs; the untagged `FETCH` answers and `[MODIFIED]` parsed
(async-imap fed Gmail's documented lines first). (With question 1 at
(a): `delete` of an empty, past Plus tard label on Gmail only.)
**Done when**: every allowed form passes; every refused form (bare
`EXPUNGE`, `CLOSE`, `STORE FLAGS (…)`, `\Deleted` on Gmail, `APPEND`,
`DELETE` or `CREATE` of another name, a `MOVE` elsewhere, in lowercase
and around literals) is never written and puts the account in `error`;
the read-only session still refuses every changing verb.
**Size**: M

## 4. The sender

**What**: section 3 in `owl-sync` and the daemon: each account's
records sent in order on the watch connection (DONE, the gesture, IDLE)
or the on-demand account's one; UIDs resolved at sending; chunks of
500; steps committed one by one; answers written to the store as the
server's word; outcomes (`done`, `moot`, `refused` with words,
`waiting` on offline, limits and sign-in, `checking` after a cut, three
rounds then refused); `sending` turned to `checking` at start; undo and
its `UNCHANGEDSINCE` read-then-decide. Gestures: Lu, Non lu (with the
top mark), Lire et ranger, Remettre dans la boîte, labels, the mark, on
Gmail and on a plain server (archive folder found or created as
question 2 decides; MOVE, or COPY + check + `UID EXPUNGE` without it;
moving gestures absent without UIDPLUS).
**Done when**: section 14's SYNC-03, SYNC-04, SYNC-05, SYNC-06,
SYNC-14, SYNC-34, SYNC-40, SYNC-41, S27, S28 and S29 tests pass on
Dovecot and through the Gmail layer; a gesture reaches the proxy within
3 s of being recorded while the copy runs.
**Size**: L

## 5. Plus tard

**What**: section 8: the gesture (label or folder first, then out of
the inbox); the label's name chosen at first use (question 5); the
clock (every minute, at start, on resume), overdue returns first at
start and `late` past 10 minutes; the return's read-then-decide; labels
of that form set elsewhere honoured at 9:00; "back from elsewhere"
marked when a conversation without new mail regains `\Inbox` (S15);
(question 1 (a): an empty, past day's label removed on Gmail).
**Done when**: section 14's SYNC-35, S12, S13 and S15 tests; a label set
by "the phone" comes back that day; a snooze replaced; a return after
the phone removed the label does nothing.
**Size**: M

## 6. The Trash

**What**: section 11: `trash` and `untrash`, user only; `UID MOVE` to
and from `\Trash` with `COPYUID`; labels kept in the record and put
back; `X-GM-MSGID` re-read after the round trip; no Corbeille without
`\Trash`; what the copy does after Gmail's deletion as question 6
decides.
**Done when**: through the Gmail layer and on Dovecot: a conversation
trashed then undone has its labels and inbox back; a kill at each step
ends done once; no `\Deleted`, `EXPUNGE` or `CLOSE` in the proxy's
record; an `mcp` connection's `trash` refused.
**Size**: M

## 7. Importance

**What**: section 9: `important-always` and `important-never` in
`owl-config` and `defaults.toml`; `set_important_rule`; the red dot from
direct, rule and mark, "never" winning, in the inbox's, the folds' and
the tray's queries (rules as parameters); the mark read from labels or
`$Important`; the reason's kind and, for a mark, the agent when the
journal knows it.
**Done when**: each combination's dot on a seeded store; "Toujours" on
an automated sender takes its mail out of its fold, "Jamais" on a
direct writer removes the dot; the tray turns red or blue within a
second of a rule; a mark set by "the phone" gives the dot with
"(libellé « … »)".
**Size**: M

## 8. The link: gesture requests and events

**What**: section 12's table in `owl-link` and the daemon: `gesture`
with conversations and its fields, `opened`, `undo` in words, `retry`,
`drop`, `set_important_rule`, `set_account`'s `agents_do` and
`archive_folder`, the `gesture` event at each state change with who and
counts; `agents-do` honoured; the configuration's new keys.
**Done when**: each request through the link on the bench, with a
`window` and an `mcp` hello (an agent's `trash` and `set_important_rule`
refused); the events in order for a gesture sent, refused, retried,
undone; an unknown field still ignored (protocol 1).
**Size**: M

## 9. Agents' tidying tools

**What**: section 10 in `owl-mcp`: the nine tools with their schemas,
descriptions and answers (waiting up to 5 s for the server), refusals
in words, labels refused when system, Gmail's or hocus-owl's own, or
off Gmail; the instructions' new sentence; `list_accounts` saying the
"do" right in effect. (With question 4 at (b) or (c): `annotate_fold`.)
**Done when**: through rmcp's child-process client over the bench's
daemon: exactly sixteen tools, none that sends, deletes or trashes;
each tool acts and is undone by the window's `undo`, naming the agent;
each refusal's words; 201 conversations and 601 gestures a minute
refused.
**Size**: M

## 10. The window: checking, the batch bar, toasts, opening reads

**What**: sections 4, 5 and 6 in `owl-window`: checkboxes (hover, `x`,
Shift range), "Tout cocher" in lists and search results (all pages, at
most 10,000), the batch bar and its keys, a row's hover actions, the
reader's toolbar, the next conversation after a gesture, the toast with
its countdown, Annuler and `z`, an agent's toast, opening sending
`opened`, the waiting clock, the banners' counts, the refused chip and
"Réessayer"/"Laisser"; the keys in the `?` sheet; the words in both
catalogues.
**Done when**: through iced's simulator with a seeded store and a fake
link: each control's request in order; `z` after each gesture; a
three-page search all checked; a refused record shown and retried;
screenshots of the list with checks, the batch bar, a toast, a waiting
and a refused row, in both themes and languages, beside the mockup's.
**Size**: L

## 11. The window: Plus tard, the Trash, folds

**What**: section 8's picker (its options and keys, the calendar, its
foot), the "Plus tard" place and its rows, "revenu", "revenu en
retard" and "de retour dans la boîte" chips; section 11's sheet and
"Remettre" on trashed rows; section 7's "Lire et ranger" on a fold and
the agent's detail on its line as question 4 decides.
**Done when**: through the simulator: the picker's dates under a fixed
clock (an evening, a Friday, the 31st of a month, a date in two years);
the place listing by due time; each chip on a seeded return; the Trash
sheet's count and its request only after its button; a fold's ids sent
are those shown; screenshots beside the mockup's.
**Size**: M

## 12. The window: importance and the account's settings

**What**: section 9's reason lines and "Toujours important" / "Jamais
important" links with their toasts; the settings' rules as chips with
✕; section 10's "Ce qu'ils peuvent faire" (two choices, the "Jamais"
line), shown only when agents may read; a plain server's archive folder
said in the settings (question 2).
**Done when**: through the simulator: each link's request and toast,
Annuler removing the rule; the chips add and remove; the "do" right
reaching an MCP client at its next call; screenshots beside the
mockup's.
**Size**: M

## 13. The Gmail test account, acceptance, cleanup

**What**: section 14's `gmail::` tests on the test account (each
gesture read back from a second connection, a whole conversation,
mark unread's effect in Gmail's web page, Plus tard and its return in
two minutes, the mark, the Trash and back, `UNCHANGEDSINCE`, the helper
as the phone); spike 6's report completed with the snooze's return
(22 November's snapshot); `CLAUDE.md` gains the gesture path and its
guard; the acceptance steps in French (`docs/acceptance/sprint-6.md`,
section 16); the sprint's cleanup pass over its diff.
**Done when**: `OWL_TEST_GMAIL=… cargo nextest run --run-ignored only
gmail::` passes on the test account, `status --wire` counting no
`EXPUNGE` nor `CLOSE`; the acceptance file lists the maintainer's
steps on the test account, then one real account.
**Size**: M
