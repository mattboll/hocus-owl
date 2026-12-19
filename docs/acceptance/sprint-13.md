# Sprint 13 acceptance: solidity

On your machine, in your session (decision 0003, daily-use.md section
2.8, writing.md section 4, spam.md, window-reading.md section 12). The
Gmail test account, `Essai`, for the drafts and Spam. The fonts, the
package and the keys on any account. The words quoted are the
catalogue's English; the window shows them in your language. The keys
are said for your French keyboard.

This sprint brings little to see: the reader and the extractor see no
file of yours and no socket (#250), with an AppArmor profile so that
Ubuntu lets them (#251); one meaning of "nothing written" for a draft
beside the phone's (#283); a conversation half in Spam keeps its
gestures outside Spam (#278); Ctrl types nothing in a field (#284); the
background process no longer lives on with a part of it dead (#248,
#287); the package reads no test switch (#256). The rest was checked
without you (section 0). No shots this sprint.

## 0. What was checked without you

Each ticket has its tests on the bench. No step by hand for these:

- #249: `unwrap`, `expect`, `panic` and indexing denied by the lints
  outside tests in the crates the background process runs; each index
  proven by its type or turned into a handled error.
- #252: each Blitz pass names its upstream report, or says why none.
  One draft comment, for blitz#1812, waits for your reading in the
  session's notes; nothing is posted without your go.
- #253: reference mails, measured in Firefox, guard Blitz upgrades: one
  that moves a box fails by name. The known differences are recorded;
  one is filed as #289.
- #254: what must be refused is tested: a certificate for another name,
  expired or self-signed; a keyring absent, locked or answering an
  error; the command's failures said in words.
- #255: remote images refuse every non-public range of IANA's
  registries. `64:ff9b::/96` (NAT64) is judged by the IPv4 address it
  carries, not refused whole: a network with only IPv6 needs it.
- #286, #288: two tests that failed by chance (the paced copy's, the
  runner's backoff), fixed at the root.

## 1. CI did not run

GitHub Actions stopped starting jobs on 2026-12-18: "recent account
payments have failed or your spending limit needs to be increased" (the
account's billing). The sprint's merges after `89dc547` (#250's first
half) were checked by full suites on this machine only.

Once the billing is fixed, the first CI run must be green, and its log
must say which confinement layer the runner's workers got: the tests
print it (daily-use.md section 2.8). Expected on `ubuntu-24.04`:
Landlock, with the reason the machine refuses namespaces.

## 2. Install the package (#251, #256)

As in Sprint 12: the package I build (`packaging/deb/build.sh`), then
`sudo dpkg -i` yourself ([package.md](package.md), section 3).

1. On your Debian. Expected: it installs with no message about
   AppArmor; `hocus-owl status` says the new version, and no line
   "reader: without namespaces".
2. `strings /usr/libexec/hocus-owl/* | grep -c OWL_TEST_`. Expected: `0`.
3. On an Ubuntu 24.04 machine, if you have one, the same package.
   Expected: no "AppArmor did not load" at install;
   `sudo aa-status | grep hocus-owl` names `hocus-owl-reader` and
   `hocus-owl-extract`.
4. There, a mail open in the window, then
   `sudo ls /proc/$(pidof hocus-owl-reader)/root/`. Expected: a few
   folders only (the fonts' and their configuration's), no `boot` nor
   `var`: the reader has its empty root. The whole system's list means
   it fell back to Landlock.
5. There too, after step 4 of section 3:
   `journalctl --user -u hocus-owl | grep extractor`. Expected:
   nothing. "the system refuses the extractor namespaces of its own"
   means the extractor fell back to Landlock.

## 3. Mails as before, every font (#250)

The reader now sees only the font folders: the system's, and yours.

1. Open a few mails you know well: a newsletter, a mail with a table,
   one in another script. Expected: as before Sprint 13, same fonts,
   same layout.
2. A font of your own in `~/.local/share/fonts` (or `~/.fonts`), and a
   mail whose HTML names it (sent to `Essai` from a client that lets
   you choose the font). Expected: the mail shows in that font.
3. A font linked into `~/.local/share/fonts` from elsewhere (a link to
   a font file or to a folder of fonts), close the window and open it
   again. Expected: it is used too.
4. From your other address, send `Essai` a mail with a PDF attached
   holding a word found nowhere else. Once it is here, search that
   word. Expected: the mail is found.

## 4. A draft beside the phone's (#283)

On `Essai`, Gmail's page open beside it on its Drafts (as in Sprint 12,
section 2).

1. "Reply" to a mail, type a word, wait until the draft is in Gmail's
   Drafts. Erase the word, keep the composer open. On your phone, start
   your own reply to the same mail and type a line. Expected: within a
   minute, the phone's reply is the conversation's draft, with no sheet;
   Gmail's Drafts holds the phone's only, ours is in its Trash.
2. The same, leaving the word typed. Expected: "This draft also changed
   elsewhere", the two texts side by side; nothing uploaded or moved
   until you choose.
3. The same as step 1, but add your other address in Cc instead of a
   word. Expected: the sheet opens: a recipient added is written. (In
   Sprint 12, section 2 step 4, ours yielded.)

## 5. A conversation half in Spam (#278)

On `Essai`:

1. From your other address, send `Essai` a mail. Here, report it as
   spam (`!`). From that address, reply to your own mail.
2. The inbox. Expected: the conversation is there, bold as the reply
   is; its hover and the reader's bar offer the ordinary gestures
   ("Later", "Archive", "Trash", "Spam"), no "Not spam" first.
3. "Archive" on it, then `z`. Expected: the reply alone went, and came
   back; the first mail never left Spam.
4. Spam. Expected: the conversation is there with Spam's gestures.
   Check its row (and another): the bar says "Not spam", "Read",
   "Uncheck", no "Trash" nor "Later"; `#` and `b` open nothing.
5. Open it from Spam: `#` and `b` do nothing there either.

## 6. Ctrl in a field, on your real keyboard (#284)

**No one has pressed these on a real keyboard.** Ctrl and `,` typed a
comma in the search field; the fix is tested on a simulated French and
US keyboard only. Press every line, on your French keyboard, first in
the search field, then in the composer's subject and its text:

| Key | Expected |
|---|---|
| Ctrl and `,` | nothing typed, no settings open |
| Ctrl and `;` | nothing typed |
| Ctrl and `&` `é` `"` (the 1, 2, 3 keys) | nothing typed |
| AltGr and `à` `"` `'` `(` `-` `_` `e` | `@` `#` `{` `[` `\|` `\` `€` typed |
| Ctrl+A, Ctrl+C, then Ctrl+V elsewhere | select all, copy, paste |
| Ctrl+Shift+V | pastes |
| Ctrl+Enter in the composer | sends (on `Essai`, to yourself) |

Then the "Later" picker's own field, opened with `b`: Ctrl and `,`
types nothing there either. Note here each key that does not.

## 7. Nothing to see in daily use (#248, #287)

- #248: a part of the background process that dies now stops it, and
  the session restarts it at once.
- #287: an account whose sync breaks shows an error and starts again
  after a while; the other accounts go on.

If the background process ever restarts by itself:
`journalctl --user -u hocus-owl -b`, and look for "a long task
panicked", "a long task ended without being asked to" (the task named)
or "the account's sync panicked" (the account by its id). A panic's
message is never logged, only its place. Each such line becomes a
ticket.

## 8. Known and left open

For you to rule on, one line each:

- The confined reader sees no font outside the font folders, except
  the targets of links resolved at its start.
- The AppArmor profile was never loaded on a real Ubuntu 24.04.
- An account's `report` task is still unwatched.
- `e`, ⇧I and ⇧U on rows checked in Spam send a gesture that applies to
  no mail.
- `hocus-owl status --json` prints prose on stdout when no background
  process runs.
- The release build's lack of test switch names relies on the
  optimizer; only the package's check catches a slip.
- Blitz 0.3.0-beta.8 (taffy 0.17) may make the float pass useless
  (#289).

## 9. What is left

Note here what is wrong; each point becomes a ticket.
