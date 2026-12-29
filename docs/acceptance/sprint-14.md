# Sprint 14 acceptance: code tidy

On your machine, in your session, with the installed package
([package.md](package.md), section 3). The Gmail test account, `Essai`,
for sending and the drafts. The words quoted are the window's in
French, as you see them.

This sprint changes almost nothing you can see: the code was cut along
cleaner lines (requests by domain, the composer by sub-state, the
sender in modules), the tests left the wall clock, and two security
fixes came in. What shows: a named colour pasted into the composer
keeps a colour (#263), a notification's subject shows its quotes as
quotes (#263), and seven controls are now said right to a screen reader
(#261). The rest was checked without you (section 0). No shots this
sprint.

## 0. What was checked without you

Each ticket has its tests on the bench. No step by hand for these:

- #257: the requests to the background process are grouped by domain;
  the bytes on the socket are unchanged, pinned by a test.
- #258, #259: the composer is split by sub-state, `send.rs` into
  modules; the existing tests pass unchanged.
- #260: the tests wait for events, not for the clock; the fixed waits
  left are listed, each with its reason (section 5).
- #261: a control the window shows and its description omits fails a
  test.
- #262: decision 0007: we stay on async-imap, with our own client as
  the fallback if it stalls. The note still says "proposed" until you
  accept this sprint.
- #263: one colour parser and one HTML escape for the whole workspace.
- #264: every crate is named in `docs/dev/reference.md`.
- #293: ammonia 4.2.8 (an XSS fix in the mail sanitizer, RUSTSEC-2026-0716)
  and zbus 6.10 / 5.19.2 (a crafted D-Bus message could cut a program
  off D-Bus, RUSTSEC-2026-0724); `cargo deny` passes again.

## 1. Everyday use, unchanged (#257, #258, #259)

The requests, the composer and the sender were rewritten inside; you
should see no difference. On `Essai`:

1. Open a few mails, archive one, star one, mark one unread, move one
   to "Plus tard" and bring it back. Expected: as before.
2. Write a new mail to yourself, close the composer, reopen the draft
   from the list, finish it and send it. Expected: the draft is kept,
   reopens as you left it, and the mail arrives once.
3. Reply to that mail, switch the composer to "Texte brut" and back to
   "Mise en forme", then send. Expected: as before.

## 2. A named colour pasted (#263)

1. In Firefox, open a page with a word in a named colour, for instance
   a file holding `<span style="color:navy">bleu marine</span>`.
2. Copy the word and paste it into a new mail's body ("Mise en forme").
   Expected: the word keeps a dark blue, the palette's nearest; before,
   it came in black. Try `crimson` or `olive` too.

## 3. A notification with a quote (#263)

From another address, send `Essai` a mail whose subject holds a quote
and an ampersand, such as `Le "devis" & la facture`. Expected: the
notification shows the subject as written, not `&quot;` nor `&amp;`.
GNOME's notifications read markup; on a service that does not, `&`
would still show as `&amp;` (#294, section 5).

## 4. A screen reader on the fixed controls (#261)

Start Orca (Super+Alt+S), then move with Tab and the arrows to each
of these. Expected: Orca names each one and says what it is.

- an attachment's "Enregistrer" button;
- a list row with a draft: its draft chip is said;
- the ✕ that closes "Plus tard";
- the composer's mode: two radio buttons, "Mise en forme" and
  "Texte brut", the chosen one said as selected;
- in the settings, the signature field, and its buttons said as
  disabled while a signature is kept;
- the search: a chip's ✕ and the scope choices;
- under a new-message composer, the reader is no longer read out.

Note each control Orca says nothing for, or says only "bouton".

## 5. Known and left open

For you to rule on, one line each:

- The test that compares the window to its description does not cover
  the narrow window, the add-account steps past step 2, nor a kept HTML
  signature.
- Notification bodies are escaped without asking the service whether
  it reads markup (`body-markup`): on one that does not, `&`, `<`, `>`
  show escaped (#294).
- A few fixed waits stay in the tests: proofs that nothing happens,
  spans a spec sets, moments with no event to wait for, and the Gmail
  test account's own pace. Each is named with its reason in
  `docs/dev/reference.md`, "Waits in the tests (#260)".

## 6. What is left

Note here what is wrong; each point becomes a ticket.
