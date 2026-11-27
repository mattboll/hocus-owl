# Sprint 9: the tickets

From [opening.md](opening.md), in the order to build them, with the
maintainer's choices of 2026-11-27. Each is one agent's lot on a branch
`<type>/<name>` from `sprint/9`, merged into it once its tests pass (each
new test 20 times in a row under load when it depends on time or
concurrency, 5 times otherwise, as `CLAUDE.md` says). Sizes: S (an hour
or two), M (half a day), L (a day). The issues exist (#134, #146, #147,
#148, #149, #135); each is rewritten from this list once the spec and
the mockup's "Au Sprint 9" view are approved. A ticket split in two lots
keeps its issue. Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## Out of Sprint 9

- **#16, our own Google sign-in**, entirely (choice 3): no Google Cloud
  project, no client, no link requests, no fake Google. Where GNOME's
  accounts are absent, Gmail takes an app password, which works today
  (opening.md section 2). What was found is kept in opening.md section
  9.1. Moving the issue out of the milestone is the maintainer's.
- **The Flathub submission** (#147's "then Flathub", choice 9): Flathub's
  policy wants its manifest written and its pull request opened by the
  maintainer's own hand. Sprint 9 delivers a Flatpak that builds and
  passes Flathub's linter, and its metainfo.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| 3 (#148) | a Fastmail test account with an app password (choice 8), for the acceptance | the maintainer |
| 4 (#149) | Hocuspanda's portal serving `reduced-motion` (opening.md section 6.2), so his own desktop's switch reaches the window | a Hocuspanda ticket |
| 6 (#147) | `flatpak` and `flatpak-builder` on his machine, and a clean user to install on | the maintainer |
| 8 (#146) | "Hocus Owl" checked by hand in the trademark registers (EUIPO, INPI); the scan's list of addresses read against his own and the test account's; making the repository public | the maintainer |
| 9 (#135) | an app password for the Gmail test account (its 2-Step Verification on), for opening.md section 2's acceptance | the maintainer |

## The order

Ticket 1 first: the name and the application id reach the words, the
desktop file and the window's id, which later lots build on. Then 2 and
4 can run side by side (owl-smtp and owl-sync; the window's motion); 3
follows 2. The Flatpak's code (5) needs 1's id; its package (6) follows
it. The polish pass (7) comes once every visible lot is merged; the
public repository (8) scans the final history and describes what is
built; 9 comes last.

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
`serverInfo`, the CLI's and the daemon's words; the application id
`io.github.mattboll.hocus-owl` as the window's `app_id`, the desktop
files' and icons' names, the notifications' `desktop-entry` hint, in
`packaging/` and its checks; the package's description. The command, the
folders, the keyring and the unit keep `hocus-owl`.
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

## 5. Flatpak: the code (#147)

**What**: opening.md sections 4.2 to 4.6, what the programs do when
sandboxed: the paths of the socket and `handover.json`; the tray item
under its unique name; the notifications through the portal (choice
11); the Background request and its refusal's banner; the update monitor
and `Spawn` with `LATEST_VERSION` in place of `execve`, for the
background process and the window; the reader and the extractor through
`Spawn` with `SANDBOX`, `NO_NETWORK` and `WATCH_BUS`; the GNOME accounts'
sheet without starting Settings; fakes of the portals on the bench's bus
and `OWL_TEST_SANDBOX`.
**Done when**: section 4.8's tests pass, and every existing test still
passes outside a sandbox.
**Size**: L

## 6. Flatpak: the package (#147)

**What**: opening.md sections 4.1 and 4.7: `packaging/flatpak/` (the
local repository's manifest, never sent to Flathub, on
`org.freedesktop.Platform` 26.08, the crates vendored, our Rust pinned,
the metainfo with screenshots of both themes, the desktop file and icons
by the application id, the licences of section 5.5), `build.sh`
exporting a local repository and a bundle, checked by
`flatpak-builder-lint` and `appstreamcli validate`.
**Done when**: built on the maintainer's machine, installed from the
local repository on a clean user, it signs in, copies the test account,
reads, triages and sends; `hocus-owl status` says the reader is confined
without network; an update installed meanwhile is taken without losing
a held send.
**Size**: M

## 7. The polish pass (#149)

**What**: opening.md section 6.4: every screen against the mockup, both
themes and languages, `shots::` regenerated; each difference fixed or
listed with why.
**Done when**: the maintainer approves the screenshots beside the
mockup's views.
**Size**: M

## 8. The public repository (#146)

**What**: opening.md section 5: the scan script and `.gitleaks.toml`,
run on a mirror with the pull requests' heads, and on the issues and pull
requests' texts; the maintainer's address allowed as a commit's author
or committer and in the package's `Maintainer:` field only (choice 12);
the findings at the head replaced (`.example`, the allowlist), any
secret rotated; the README for newcomers, `CONTRIBUTING.md`,
`SECURITY.md`, the issue templates; `cargo about`'s licences in both
packages; the scan as a CI step and before each pull request.
**Done when**: the scan of every commit finds no secret and no address
outside the allowlist; the maintainer read the list it printed and the
README as a newcomer would. Making it public, as it is (choice 13), is
his act, after the trademark check.
**Size**: M

## 9. Acceptance and cleanup (#135)

**What**: opening.md section 7: `docs/acceptance/sprint-9.md` in French
(among its steps, the Gmail test account added with an app password on a
user without GNOME's accounts); `CLAUDE.md` with this sprint's tests,
fakes, variables and commands; the cleanup pass over the sprint's diff.
**Done when**: the acceptance file lists the maintainer's steps.
**Size**: S
