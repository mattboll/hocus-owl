# Sprint 9: the tickets

From [opening.md](opening.md), in the order to build them. Each is one
agent's lot on a branch `<type>/<name>` from `sprint/9`, merged into it
once its tests pass (each new test 20 times in a row under load when it
depends on time or concurrency, 5 times otherwise, as `CLAUDE.md` says).
Sizes: S (an hour or two), M (half a day), L (a day). The issues exist
(#134, #16, #146, #147, #148, #149, #135); each is rewritten from this
list once the spec and the mockup's "Au Sprint 9" view are approved. A
ticket split in two lots keeps its issue. Every visible lot's merge
shows its screenshots beside the mockup's for the maintainer to judge.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| 1 (#134) | the name (choices 1 and 2); the repository renamed on GitHub if it changes | the maintainer |
| 3 (#148) | a non-Gmail test account (choice 8), for the acceptance only | the maintainer |
| 6 (#16) | a Google Cloud project, its consent screen in Testing, a "Desktop app" client, the test account added as a tester (choices 3, 5, 6), for the acceptance only: tickets 4 and 6 are tested on the bench's fake Google | the maintainer |
| 4, 6 (#16) | **Google's verification**: a domain, a homepage, a privacy policy, a demo video, about six weeks, a paid assessment every year | the maintainer, **out of Sprint 9** (choice 3) |
| 7, 8 (#147) | the application id (choice 10); `flatpak` and `flatpak-builder` on his machine and a clean user to install on (8) | the maintainer |
| 8 (#147) | **Flathub**: a manifest written and a submission opened by his own hand (its generative-AI policy forbids an agent's), reviewers' time | the maintainer, **out of Sprint 9** (choice 9) |
| 5 (#149) | Hocuspanda's portal serving `reduced-motion` (opening.md section 6.2), so his own desktop's switch reaches the window | a Hocuspanda ticket |
| 10 (#146) | reading the scan's list of addresses against his own and the test account's; choices 12 and 13; making the repository public | the maintainer |

Two parts of the tickets as written leave the sprint: Google's
verification (#16 lists it; it is weeks of Google's time and a yearly
fee, not code) and the Flathub submission (#147's "then Flathub").
Sprint 9 still delivers what each needs from the repository: a client
ready to submit; a Flatpak that builds and passes Flathub's linter, and
a metainfo. Flathub's own manifest stays his to write: "Disclosure does
not exempt manifests" from its rule.

## The order

Ticket 1 first: the name and the application id reach the words, the
desktop file and the window's id, which later lots build on. Then 2, 4
and 5 can run side by side (owl-smtp and owl-sync; owl-secrets and the
daemon's sign-in; the window's motion); 3 follows 2, 6 follows 4. The
Flatpak's code (7) needs 1's id and can start once 4 is merged (both
touch the daemon's sign-in and notifications); its package (8) follows
it. The polish pass (9) comes once every visible lot is merged; the
public repository (10) scans the final history and describes what is
built; 11 comes last.

## 0. The spec and the mockup

**What**: opening.md, these tickets, the mockup's "Au Sprint 9" view
(S36 to S39).
**Done when**: the maintainer approved the spec, answered its choices,
and checked the view.
**Size**: M

## 1. The displayed name (#134)

**What**: opening.md section 1: the name in the catalogue (French and
English), the window's title, the header's accessible name, the tray's
title and tooltip, the notifications' `app_name`, the MCP server's
`serverInfo`, the CLI's and the daemon's words; the application id
(choice 10) as the window's `app_id`, the desktop files' and icons'
names, the notifications' `desktop-entry` hint, in `packaging/` and its
checks; the package's description. With choice 2's second option, also
the command, the folders' move and the keyring's attribute (then M).
**Done when**: `owl-words`' build refuses "hocus-owl" in a text; the
tray's, the notifications' and the window's tests read the name; `shots::`
and the .deb's `check.sh` show it; the maintainer sees it in the window,
the tray, a notification and the launcher.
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

**What**: opening.md section 3.3: `find_server`'s SMTP side (SRV
`_submissions`, `_submission`, Google's MX, `smtp.<domain>` on 465 then
587, each tried); Outlook and Microsoft 365 refused in words; the sheet's
"Un serveur de courrier" with its found servers, "Modifier" (IMAP, SMTP,
Identifiant), the app-password words for Gmail, Fastmail and iCloud
(choice 7); the account's settings' servers line, "Modifier les
serveurs" tried before kept, "Les envoyés vont dans"; `find_server`,
`try_sign_in`, `add_account`, `set_account`'s new fields; the words in
French and English.
**Done when**: section 3.5's daemon and window tests pass with the test's
DNS; `shots::` of the sheet and the settings beside S37's; on the
non-Gmail test account (choice 8), the maintainer adds it, reads,
archives and sends a reply to himself, its copy in Envoyés.
**Size**: M

## 4. Our Google sign-in, in the background process (#16)

**What**: opening.md sections 2.2, 2.3 and 2.7: `owl_bench::FakeGoogle`
and `OWL_TEST_GOOGLE`; `owl-secrets`' Google sign-in (PKCE, the loopback
listener, the exchange with `ureq`, the ID token's address, refresh 5
minutes before expiry, the keyring item `google-refresh`); `sign-in =
"google"`; the link's `google_sign_in`, `google_cancel`, the event
`google_attempt`; *needs sign-in* `google_refused` and its Sprint 8
notification; the client's file (choice 5) and `OWL_GOOGLE_CLIENT`.
**Done when**: section 2.7's `google::`, `add_account::google…` and
`signin::google…` tests pass; no token, code or verifier in any log.
**Size**: L

## 5. Motion (#149)

**What**: opening.md sections 6.1 to 6.3: the kit's `ui::motion` (times,
curves), the list's rows leaving, arriving, coming back, a fold archived,
the sheets, the toasts and the outbox's bars; frames only while
something moves; the Settings portal's `reduced-motion` (and GNOME's
`enable-animations`) read and followed; with it, nothing moves and the
countdowns are still (choice 15).
**Done when**: section 6.5's `motion::` tests pass; `shots::motion`'s
frames, both themes, assembled into the recording the maintainer
approves; with reduced motion, nothing moves.
**Size**: M

## 6. Our Google sign-in, in the window (#16)

**What**: opening.md section 2.1: the sheet without GNOME's accounts
("Se connecter avec Google", the wait, the refusals' words), the browser
opened through the OpenURI portal, "Se reconnecter" for a Google account,
the plain page the browser shows after Google; the words in French and
English.
**Done when**: the window's `accounts::` and `signin::` tests pass;
`shots::` beside S38's; with the project in Testing and the test account
its tester, the maintainer adds the test account on a user without
GNOME's accounts.
**Size**: M

## 7. Flatpak: the code (#147)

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

## 8. Flatpak: the package (#147)

**What**: opening.md sections 4.1 and 4.7: `packaging/flatpak/` (the
local repository's manifest, never sent to Flathub, on
`org.freedesktop.Platform` 26.08, the crates vendored, our
Rust pinned, the metainfo with screenshots of both themes, the
desktop file and icons by the application id, the licences of section
5.5), `build.sh` exporting a local repository and a bundle, checked by
`flatpak-builder-lint` and `appstreamcli validate`.
**Done when**: built on the maintainer's machine, installed from the
local repository on a clean user, it signs in, copies the test account,
reads, triages and sends; `hocus-owl status` says the reader is confined
without network; an update installed meanwhile is taken without losing
a held send.
**Size**: M

## 9. The polish pass (#149)

**What**: opening.md section 6.4: every screen against the mockup, both
themes and languages, `shots::` regenerated; each difference fixed or
listed with why.
**Done when**: the maintainer approves the screenshots beside the
mockup's views.
**Size**: M

## 10. The public repository (#146)

**What**: opening.md section 5: the scan script and `.gitleaks.toml`,
run on a mirror with the pull requests' heads, and on the issues and pull
requests' texts; the findings at the head replaced (`.example`, the
allowlist), any secret rotated; the README for newcomers,
`CONTRIBUTING.md`, `SECURITY.md`, the issue templates; `cargo about`'s
licences in both packages; the scan as a CI step and before each pull
request; choices 12 and 13 applied.
**Done when**: the scan of every commit finds no secret and no address
outside the allowlist; the maintainer read the list it printed and the
README as a newcomer would. Making it public is his act, after.
**Size**: M

## 11. Acceptance and cleanup (#135)

**What**: opening.md section 7: `docs/acceptance/sprint-9.md` in French;
`CLAUDE.md` with this sprint's tests, fakes, variables and commands; the
cleanup pass over the sprint's diff.
**Done when**: the acceptance file lists the maintainer's steps.
**Size**: S
