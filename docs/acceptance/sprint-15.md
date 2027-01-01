# Sprint 15 acceptance: what a Gmail user misses

On your machine, in your session, with the installed package
([package.md](package.md), section 3). The Gmail test account, `Essai`,
where a step says so; your own account only where a step needs real
mail (a newsletter, an invitation). The words quoted are the window's
in French, as you see them. The approved look is the mockup's view
"Au Sprint 15", scenarios S57 to S61; the spec is
[gmail-misses.md](../spec/gmail-misses.md).

Six things you can see: "Se désabonner" (#265), `OR` and groups in
the search (#266), Ctrl+F in the open mail (#267), "Imprimer" (#268),
the spell-check (#269) and the invitations' cards (#270). Two security
updates came in without a change you can see (section 0).

## 0. What was checked without you

Each ticket has its tests on the bench. No step by hand for these:

- #265: unsubscribing is the window's only: the MCP server and the CLI
  are refused; "Annuler" sends nothing; one-click posts once, with no
  cookie, and its address never reaches the log; the mail way, a
  refusal (410), Spam and header-only copies are tested.
- #266: how Gmail binds `OR` against the space was measured on the test
  account (`a b OR c` is `a (b OR c)`; a lowercase `or` is a word).
- #267, #268, #270: S58, S59 and S61 are screenshotted light and dark;
  the print dialog is a fake portal on the bench (printed, or
  cancelled: nothing printed, no toast).
- #296: html2text 0.17.5 (RUSTSEC-2026-0736: a trapped link's address
  could carry terminal escapes into the text we draw from HTML).
- #297: ammonia 4.2.9 (RUSTSEC-2026-0756, deeply nested CSS crashed
  it), zbus 5.19.3 and 6.12.0 (RUSTSEC-2026-0752, a stall), zgvariant
  2.1.0 (RUSTSEC-2026-0751, memory exhausted). `cargo deny` passes.

## 1. Unsubscribe (#265)

1. In your inbox, hover a fold of newsletters, then focus it with the
   keys. Expected: "Se désabonner" at the line's end; always in the
   opened fold's head; in the reader, next to the sender.
2. Open a mail in Spam, one you sent, and one the window warns about
   (sender not verified).
   Expected: no "Se désabonner" at all (absent, not greyed).
3. On a newsletter, click "Se désabonner", then "Annuler" (or `z`)
   before 10 s. Expected: "Désabonnement de … dans 10 s", then nothing
   sent.
4. **Only on a newsletter you really want to leave**: click "Se
   désabonner" and let the 10 s pass. Expected, for one-click: "Désabonné
   de … : il faut parfois quelques jours à l'expéditeur". A mail that
   offers only a mail: "Mail de désabonnement à … dans 10 s", then the
   outbox's bar says "Envoyé", and the mail is in Envoyés. A mail that
   offers only a page: "Page de désabonnement ouverte dans le
   navigateur", nothing sent by us.
5. When that source writes again: its fold says "Désabonné le …, N mails
   depuis"; in the reader, the chip is on the head's second line.

## 2. Search with OR and groups (#266)

1. Search `from:<someone> OR from:<someone else>` with two real
   senders. Expected: the mails of both.
2. Search `{facture devis}`, then `-{facture devis}`. Expected: mails
   with either word; then mails with neither.
3. Search `subject:(réunion lundi)`. Expected: both words in the
   subject.
4. Search `(facture`, then `facture OR`. Expected: refused in plain
   words, the part underlined: "Une parenthèse n'est pas fermée", "OR
   attend un mot de chaque côté".

## 3. Find in the open mail (#267)

1. Open a long conversation with folded mails; press Ctrl+F and type a
   word you know is in a folded one. Expected: "Chercher dans cette
   conversation", every hit marked, the count "1 sur N"; the folded
   mail opens.
2. Enter, F3 or Ctrl+G, then with Shift. Expected: next and previous,
   wrapping around, the current hit stronger and scrolled into view.
3. Type `ecole` in a mail holding "École". Expected: found.
4. Type nonsense. Expected: "Aucun résultat", the field's border red.
5. Escape. Expected: the marks go, the mails the find opened fold back.

## 4. Print (#268)

1. Open a conversation of a few mails, one with an image. Press Ctrl+P
   (or "Imprimer", last in the toolbar). Expected: "Préparation de
   l'impression…", then GNOME's dialog.
2. **One real print to a file**: choose "Imprimer dans un fichier", PDF,
   and open it. Expected: at the top the account, the subject and the
   count; each mail's head then its body, in the light theme even if
   the window is dark; every mail, folded ones too; no paragraph cut
   across two pages nor printed twice; a blocked image as its grey
   placeholder.
3. Click the printer icon in one mail's head. Expected: that mail only.

## 5. Spell-check (#269)

It needs the dictionaries `hunspell-fr` and `hunspell-en-us`: the
package recommends them; check with `dpkg -l hunspell-fr
hunspell-en-us`, or install them.

1. In a new mail, type `Bonjour, je t'envoie le documant` and `the
   meeting is tomorow`. Expected: a red wavy line under both misspelt
   words, once you stop typing; `Bonjour` and `meeting` not underlined.
2. Right-click `documant`, then put the cursor in `tomorow` and press
   Shift+F10. Expected: up to five suggestions; Enter replaces the word;
   Ctrl+Z brings it back in one step.
3. Type a name the dictionary does not know, then "Ajouter au
   dictionnaire". Expected: no longer underlined, here and in a mail
   from your other account.
4. Reply to a mail. Expected: the quoted lines and the signature not
   underlined.
5. Click « abc » at the end of the formatting bar. Expected: it is
   struck through and the lines go; a new mail has the check on again.

## 6. Invitations (#270)

1. Open a Google Calendar invitation in your mail. Expected: a card
   above the mail: "Invitation", the day and hours in local time (and
   the event's own zone when it differs), the place (a call's link as a
   link), the organiser, "toi et N autres" with the list on a click,
   your answer if given.
2. **The Google Agenda link**: click "Ouvrir dans Google Agenda", in a
   browser signed in to that account: `Essai`'s with an invitation sent
   to it, or your own signed-in browser with one of yours. Expected: the
   event's day opens in that account, not another one you are signed in
   to. Answer there only if you mean it: Google tells the organiser.
3. An updated invitation. Expected: "Mise à jour", the old time struck
   through beside the new one; the earlier mail's card says "Remplacée
   le …" with a link.
4. A cancelled one. Expected: "Annulé", the title struck, the card grey.
5. From the card's menu, "Enregistrer le fichier .ics". Expected: the
   file is saved; the calendar part is no longer in the attachments.

## 7. Approved deviations from the mockup

You chose these after the mockup; they are as you see them:

- Unsubscribing by mail: the toast goes at the end of the 10 s, and the
  outbox's bar says "Envoyé", as for any mail.
- "Désabonné le …, N mails depuis" is on the reader's head's second
  line, after « à toi », not beside the sender.
- One mail is printed from a printer icon in each open mail's head, not
  from a menu entry "Imprimer ce mail".
- The spell-check's switch is the « abc » button of the composer, for
  the mail being written, not a setting.
- An updated invitation shows the old time struck through (the spec did
  not have it).

## 8. Known and left open

For you to rule on, one line each:

- Printing: gradients print as one solid colour (their middle one), and
  shadows are dropped.
- The extractor, confined, now reads the system's time-zone database
  (`/usr/share/zoneinfo`, read only, nothing else); the package depends
  on `tzdata` (your choice of 2027-01-01).
- `in:trash` inside one branch of an `OR` could not be measured on
  Gmail: the old rule stays, the Trash joins the whole query when asked
  for anywhere, not negated.
- The spec's "Dictionnaire français absent" in the account settings is
  not there: a missing dictionary's language is silently not checked.

## 9. What is left

Note here what is wrong; each point becomes a ticket.
