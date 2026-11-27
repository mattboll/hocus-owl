# Sprint 9: the tickets

From [opening.md](opening.md), in the order to build them, with the
maintainer's choices of 2026-11-27. Each is one agent's lot on a branch
`<type>/<name>` from `sprint/9`, merged into it once its tests pass (each
new test 20 times in a row under load when it depends on time or
concurrency, 5 times otherwise, as `CLAUDE.md` says). Sizes: S (an hour
or two), M (half a day), L (a day). The issues exist (#134, #146, #148,
#149, #135); each is rewritten from this list once the spec and the
mockup's "Au Sprint 9" view are approved. A ticket split in two lots
keeps its issue. Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## Out of Sprint 9

Both in the milestone "Someday, maybe" (the maintainer moved them on
2026-11-27):

- **#16, our own Google sign-in** (choice 3): no Google Cloud project, no
  client, no link requests, no fake Google. Where GNOME's accounts are
  absent, Gmail takes an app password, which works today (opening.md
  section 2). What was found: opening.md section 9.1.
- **#147, the Flatpak**, Flathub with it: heavy for a use not yet sure.
  No manifest, no portals' code, no rename of the window's id, the
  desktop file or the icons. Others install the .deb or build from
  source. What was found: opening.md section 9.2.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| 3 (#148) | a Fastmail test account with an app password (choice 8), for the acceptance | the maintainer |
| 4 (#149) | Hocuspanda's portal serving `reduced-motion` (opening.md section 6.2), so his own desktop's switch reaches the window | a Hocuspanda ticket |
| 6 (#146) | "Hocus Owl" checked by hand in the trademark registers (EUIPO, INPI); the scan's list of addresses read against his own and the test account's; making the repository public | the maintainer |
| 7 (#135) | an app password for the Gmail test account (its 2-Step Verification on), for opening.md section 2's acceptance | the maintainer |

## The order

Ticket 1 first: the name reaches the words the later lots add to. Then 2
and 4 can run side by side (owl-smtp and owl-sync; the window's motion);
3 follows 2. The polish pass (5) comes once every visible lot is merged;
the public repository (6) scans the final history and describes what is
built; 7 comes last.

## 0. The spec and the mockup

**What**: opening.md, these tickets, the mockup's "Au Sprint 9" view
(S36, S37, S39; S38 marked taken out).
**Done when**: the maintainer approved the spec (his choices are in it)
and checked the view.
**Size**: M

## 1. The displayed name: Hocus Owl (#134)

**What**: opening.md section 1: Hocus Owl in the catalogue (French and
English), the window's title, the header's accessible name, the tray's
title and tooltip, the notifications' `app_name`, the MCP server's
`serverInfo`, the CLI's and the daemon's words, the desktop files'
`Name`, the package's description. The command, the folders, the
keyring, the unit, the window's Wayland `app_id`, the desktop files' and
icons' file names keep `hocus-owl`.
**Done when**: `owl-words`' build refuses "hocus-owl" in a text but as
the command; the tray's, the notifications' and the window's tests read
the name; `shots::` and the .deb's `check.sh` show it; the maintainer
sees it in the window, the tray, a notification and the launcher.
**Size**: S

## 2. Sending from a plain server (#148)

**What**: opening.md section 3.2: STARTTLS on 587 in `owl-smtp`; the
gesture session's `APPEND` to `\Sent` (writing.md section 12's form) and
its guard's cases; the Sent folder found by special use, else by name,
never created; the outbox's copy record on a `ClientSaves` server
(marker, SYNC-14, SYNC-22), `ServerSaves` detected; `unknown` asking at
once on a `ClientSaves` server, looked for in `\Sent` on a `ServerSaves`
one; the runner's submission for every account (`Runner::submitting`),
the daemon's `send` no longer `gmail_only`; `smtp` and `user` in the
configuration and `defaults.toml`.
**Done when**: section 3.5's `owl-smtp`, `owl-imap`, `owl-sync` and
daemon tests pass, among them a kill at each step of a plain send; the
copy's and gestures' plain-server tests still pass.
**Size**: L

## 3. Adding and setting a plain account (#148)

**What**: opening.md sections 2.1 and 3.3: `find_server`'s SMTP side
(SRV `_submissions`, `_submission`, Google's MX, `smtp.<domain>` on 465
then 587, each tried); Outlook and Microsoft 365 refused in words; the
sheet's "Un serveur de courrier" with its found servers, "Modifier"
(IMAP, SMTP, Identifiant), the app-password words for Gmail, Fastmail
and iCloud (choice 7), the only way offered where GNOME's accounts are
absent; the account's settings' servers line, "Modifier les serveurs"
tried before kept, "Les envoyés vont dans"; `find_server`,
`try_sign_in`, `add_account`, `set_account`'s new fields; the words in
French and English.
**Done when**: section 3.5's daemon and window tests pass with the test's
DNS; `shots::` of the sheet (a Fastmail address, a Gmail one without
GNOME's accounts) and the settings beside S37's; on the Fastmail test
account, the maintainer adds it, reads, archives and sends a reply to
himself, its copy in Envoyés.
**Size**: M

## 4. Motion (#149)

**What**: opening.md sections 6.1 to 6.3: the kit's `ui::motion` (times,
curves), the list's rows leaving, arriving, coming back, a fold archived,
the sheets, the toasts and the outbox's bars; frames only while
something moves; the Settings portal's `reduced-motion` (and GNOME's
`enable-animations`) read and followed; with it, nothing moves and the
countdowns are still, the outbox bar's seconds in text (choice 15).
**Done when**: section 6.5's `motion::` tests pass; `shots::motion`'s
frames, both themes, assembled into the recording the maintainer
approves; with reduced motion, nothing moves.
**Size**: M

## 5. The polish pass (#149)

**What**: opening.md section 6.4: every screen against the mockup, both
themes and languages, `shots::` regenerated; each difference fixed or
listed with why. With it, #181 (the reader's primary and secondary
buttons) and #182 (read and unread told apart, the new mail standing
out): first their mockup and the maintainer's approval, then the code.
**Done when**: the maintainer approved #181's and #182's mockup, and
approves the screenshots beside the mockup's views; the list's budget
still holds.
**Size**: M

## 6. The public repository (#146)

**What**: opening.md section 5: the scan script and `.gitleaks.toml`,
run on a mirror with the pull requests' heads, and on the issues and pull
requests' texts; the maintainer's address allowed as a commit's author
or committer and in the package's `Maintainer:` field only (choice 12);
the findings at the head replaced (`.example`, the allowlist), any
secret rotated; the README for newcomers, `CONTRIBUTING.md`,
`SECURITY.md`, the issue templates; `cargo about`'s licences in the
.deb; the scan as a CI step and before each pull request.
**Done when**: the scan of every commit finds no secret and no address
outside the allowlist; the maintainer read the list it printed and the
README as a newcomer would. Making it public, as it is (choice 13), is
his act, after the trademark check.
**Size**: M

## 7. Acceptance and cleanup (#135)

**What**: opening.md section 7: `docs/acceptance/sprint-9.md` in French
(the .deb as today; among its steps, the Gmail test account added through
"Un serveur de courrier" with an app password); `CLAUDE.md` with this
sprint's tests, variables and commands; the cleanup pass over the
sprint's diff.
**Done when**: the acceptance file lists the maintainer's steps.
**Size**: S
