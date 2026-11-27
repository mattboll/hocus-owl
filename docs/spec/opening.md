# Sprint 9: opening

Status: **proposed**, for the maintainer's approval, with the mockup's
"Au Sprint 9" view (section 8); his choices of 2026-11-27 are in
"Choices, confirmed" at the end. Tickets:
[sprint-9-tickets.md](sprint-9-tickets.md). Built on decisions
[0003](../decisions/0003-html-rendering.md) (licences) and
[0006](../decisions/0006-sign-in.md) (signing in), and on
[daily-use](daily-use.md) (the package, the session's start, the
upgrade, a sign-in told), [copy](copy.md) (signing in, plain servers),
[window-reading](window-reading.md) section 8 (adding an account),
[triage](triage.md) section 12 (the gesture guard) and
[writing](writing.md) sections 6 and 12 (sending, the guards), which it
extends and does not redesign. Needs §3 ("free and open source"), §6,
§7 (the name, other providers, signing in).

## In one page

Sprint 9 lets others install hocus-owl: its name, **Hocus Owl** (1);
Gmail where GNOME's accounts are absent, with an **app password**, as it
already works (2); **servers other than Gmail**, read, tidied and now
sent from (3); a **Flatpak**, in a local repository (4); the **public
repository** (5); and the mockup's **motion**, stilled when the desktop
asks (6). The acceptance (7), the mockup (8), what is left for later (9)
and what waits outside the repository (10) close it.

Our own "Se connecter avec Google" (#16) is not in it (choice 3): Google
reviews an application asking for the mail scope in about six weeks,
then asks a paid security assessment every year, local clients
included. What this spec found is kept in section 9.1.

| Scenario | What this sprint gives it |
|---|---|
| S36 (new) | Hocus Owl, everywhere he reads it: the window, the owl's tooltip, the notifications, the launcher |
| S37 (new) | An account at another provider: its IMAP and SMTP found from the address, read, tidied, a reply sent and copied into Envoyés; a Gmail address without GNOME's accounts, by an app password |
| S38 | Taken out of Sprint 9: our own Google sign-in, later (9.1) |
| S39 (new) | The list, the sheets, the toasts and the outbox's bar move; with the desktop's reduced motion, nothing moves |
| S3 | Léo's school account can send |
| S20 | On a plain server, a send whose outcome is unknown asks at once |

## 1. The displayed name (#134)

The mockup, the window and the package say "hocus-owl", the
repository's name, "until its displayed name is chosen" (README). The
name is **Hocus Owl** (choice 1): the repository's name written as a
name, so nothing technical moves (1.2).

### 1.1 Where it shows

| Place | Today | Sprint 9 |
|---|---|---|
| The window's title | `hocus-owl` | Hocus Owl |
| The window's application id (Wayland `app_id`) | `hocus-owl` | `io.github.mattboll.hocus-owl` (section 4.1), so the desktop matches the window to its launcher in the .deb and the Flatpak alike |
| The header's mark | its accessible name `hocus-owl` | Hocus Owl |
| The owl in the tray | `Title` and the tooltip's first line | Hocus Owl |
| Notifications | `app_name` `hocus-owl`, hint `desktop-entry` `hocus-owl` | Hocus Owl; the hint the application id |
| The launcher | `hocus-owl.desktop`, `Name=hocus-owl`, icons `hocus-owl.png` | `io.github.mattboll.hocus-owl.desktop`, `Name=Hocus Owl`, icons by the application id (Flatpak requires both) |
| The catalogue | sentences that say "hocus-owl" (French and English) | Hocus Owl, written in the files (a name is not translated) |
| The CLI, the background process | their English words say "hocus-owl" | Hocus Owl |
| The MCP server | `serverInfo.name` `hocus-owl` | Hocus Owl |
| The package | `Description`, `Upstream-Name` | Hocus Owl |
| The README | `hocus-owl` | Hocus Owl (section 5) |

No "À propos" window (choice 14): the version is `hocus-owl --version`
and `hocus-owl status`, the licences ship with the package (section
5.5), and the desktop's software centre shows the rest from the metainfo
(section 4.1).

### 1.2 What keeps `hocus-owl`

Everything a person types or a machine keeps: the repository's name, the
command (`hocus-owl`, `hocus-owl mcp --agent NAME`, so the MCP line he
set keeps working), the five programs' file names,
`/usr/libexec/hocus-owl/`, the package's name, the folders
(`~/.config/hocus-owl`, `~/.local/share/hocus-owl`,
`$XDG_RUNTIME_DIR/hocus-owl`), the keyring's attribute `application =
hocus-owl`, the user unit `hocus-owl.service`, the crates (`owl-*`) and
the `OWL_*` variables. Nothing moves, nothing migrates.

### 1.3 Tests

`owl-words`' build refuses a text that says "hocus-owl" other than as
the command (a test of the catalogue); the daemon's `tray::` reads the
title and the tooltip, and `notify::` the `app_name` and hint; the
window's `shots::` show the header; `packaging/deb/check.sh` reads the
desktop file's name and id.

## 2. Gmail where GNOME's accounts are absent: an app password

Our own Google sign-in (#16) leaves Sprint 9 (choice 3; what this spec
found about it is kept in section 9.1). Where GNOME's accounts are absent
(KDE, Hocuspanda without GNOME's daemon, the Flatpak on such a desktop),
a Gmail or Workspace account signs in with an **app password**, decision
0006's fallback.

### 2.1 What he sees

- **The sheet** (window-reading.md section 8) without GNOME's accounts
  offers only "Un serveur de courrier" (section 3.3's words).
- **A Gmail address** (`gmail.com`, `googlemail.com`, or a domain whose
  MX is at Google): "Serveurs trouvés depuis l'adresse : imap.gmail.com ·
  smtp.gmail.com:465", and today's "Gmail demande un mot de passe
  d'application, pas celui du compte (validation en deux étapes
  d'abord)." with "Le créer", which opens Google's page.
- **A refusal** says copy.md section 5's words ("Gmail a refusé le mot de
  passe d'application…", "Gmail veut un mot de passe d'application…");
  signing in again is "Coller le nouveau" (window-reading.md section 8).
- **Google's limits**: app passwords need 2-Step Verification, "might" be
  unavailable on "a work, school, or another organization account", with
  Advanced Protection or security keys only, and are revoked when the
  account's password changes
  ([support 185833](https://support.google.com/accounts/answer/185833))
  [V]. Such an account can be added only where GNOME's accounts are,
  until the sign-in of section 9.1.

### 2.2 How: the Gmail path, as built

- **Adding** (`try_sign_in`, `add_account`): the server found is
  `imap.gmail.com:993`, so the account is `provider = "gmail"`, `sign-in
  = "app-password"`, its password in the keyring (the daemon's
  `src/adding.rs`).
- **The copy** is Gmail's whatever the sign-in: Gmail mode is the
  server's `X-GM-EXT-1` (copy.md section 2: All Mail, labels,
  `X-GM-MSGID`, `X-GM-THRID`); the password goes through `LOGIN` (copy.md
  section 5).
- **Gestures** are Gmail's: labels, Plus tard's labels, the mark
  (triage.md).
- **Sending** goes to `smtp.gmail.com:465`, implicit TLS, `AUTH PLAIN`
  with the same user and app password (`owl-sync`'s
  `runner/posting.rs`: an app password becomes `owl_smtp`'s `Plain`
  credentials); Gmail files the sent copy itself, looked for by
  `rfc822msgid:` (writing.md section 6).
- **Tested on the bench today**: `owl-sync`'s `outbox::` sends through
  the Gmail layer with app-password credentials (`AUTH PLAIN`);
  `owl-smtp`'s `session::` signs in with `PLAIN`; the daemon's `signin::`
  has an account signing in with an app password. **Not yet on the real
  Gmail**: the test account's `gmail::` tests take GNOME's token.

So it works today. Sprint 9 changes only the sheet's words (ticket 3)
and, in the Flatpak, where the password is kept (the Secret portal,
section 4.2, ticket 5). Its proof is the acceptance: the Gmail test
account added with an app password on a clean user without GNOME's
accounts (section 7), which needs an app password for the test account
(section 10).

### 2.3 Safety

Nothing new: the password is never shown, never in a file, never logged
(foundations section 7); signing in changes nothing on the server.

## 3. Providers other than Gmail (#148)

### 3.1 What is already there

Sprints 3 to 6 built plain IMAP servers beside Gmail: the copy and
keeping up (copy.md section 2: mailboxes by special use, conversations by
References), the gestures (triage.md: the archive folder found or
created, Plus tard's folders, the mark as the keyword `$Important`, the
Trash, moves without MOVE), "Un serveur IMAP" in the sheet with
`find_server` and an app password in the keyring, all tested on the
bench's Dovecot without the Gmail layer. What Sprint 7's MVP cut left
(writing.md section 6, "As built") is **sending**: `send` answers
`gmail_only` for them. This section builds it, and what the sheet and
the settings need for it.

### 3.2 Sending from a plain server

What writing.md sections 6 and 12 designed, built now:

- **The submission server**, the account's `smtp = "host:port"`,
  found by `find_server` beside the IMAP one (3.3).
- **STARTTLS on 587** in `owl-smtp`, beside implicit TLS on 465: the
  server must offer it and the upgrade must succeed, or nothing is sent
  ("never without TLS"; a certificate refused is the account's state in
  words, as for IMAP). The guard already allows only `EHLO`, `STARTTLS`
  and `QUIT` before TLS.
- **Sign-in**: `AUTH PLAIN` with the account's user and app password,
  the IMAP item's. A server offering no `PLAIN` is said in words.
- **The copy in Envoyés**: on a `ClientSaves` server, after `accepted`, a
  record APPENDs the bytes sent, with their `Bcc:`, to the `\Sent`
  mailbox with `(\Seen)`, through the gesture session's `APPEND` (the
  form writing.md section 12 allows, built now: one literal, at most the
  account's limit, its bytes skipped by the guard). Marker: the
  Message-ID, so an APPEND whose answer was lost is found by `UID SEARCH
  HEADER Message-ID` and never made twice (SYNC-14). A failure never
  makes the mail "not sent": "Envoyé ; copie dans Envoyés pas encore
  faite", retried (SYNC-22). **A server that files its own** shows two
  copies after the first send: `ServerSaves` from then on, the extra copy
  left where it is (writing.md section 6).
- **Which Sent**: `\Sent`; without the special use, an existing folder
  named Sent, Sent Items, Sent Messages, Envoyés or Éléments envoyés,
  the account's settings saying which; none: no copy, said there. Never
  created: a folder the phone does not show would hide mail.
- **An uncertain send** (`unknown`): on a `ClientSaves` server nothing
  can be checked, so the bar asks at once: "Envoi incertain : <serveur>
  n'a pas répondu après le message. Il est peut-être parti." with
  Renvoyer and Garder en brouillon (writing.md section 6). On a
  `ServerSaves` server it is looked for in `\Sent` by Message-ID, as on
  Gmail.
- **Drafts** stay on this computer for every account, as Sprint 7's MVP
  left them (Sprint 10).

### 3.3 Adding the account, and its settings

"Un serveur IMAP" becomes **"Un serveur de courrier"**, its line "son
adresse et son mot de passe ; les serveurs sont trouvés depuis
l'adresse":

- **Asked**: the address and the password. A provider that wants an app
  password says so under the field, with "Le créer" opening its page:
  Gmail (today's), and, known by the server found, Fastmail and iCloud
  (choice 7). The password goes to the keyring, as today.
- **Found** (`find_server`, no third-party lookup service, tested with
  `OWL_TEST_DNS`): IMAP as today (Gmail's domains, SRV `_imaps._tcp`, an
  MX at Google, `imap.<domain>:993`); SMTP by SRV `_submissions._tcp`
  (465, RFC 8314), then `_submission._tcp` (587, RFC 6186), an MX at
  Google (`smtp.gmail.com:465`), else the IMAP host with `imap.` turned to
  `smtp.` on 465, then 587. Each candidate is tried (TLS, `CAPABILITY` or
  `EHLO`) before it shows; the sheet says "Serveurs trouvés depuis
  l'adresse : imap.fastmail.com · smtp.fastmail.com:465". **"Modifier"**
  shows the three fields behind it: Serveur IMAP, Serveur SMTP,
  Identifiant (the address unless he changes it).
- **Found on 2026-11-27** (`dig`, the servers' greetings): SRV records
  name Fastmail's, Posteo's, iCloud's and Infomaniak's servers;
  `imap.<domain>` and `smtp.<domain>` exist for mailbox.org, GMX, Orange,
  Free and La Poste; Yahoo publishes neither (`imap.mail.yahoo.com`: he
  types it). Fastmail's server announces CONDSTORE, QRESYNC, MOVE,
  UIDPLUS, SPECIAL-USE and IDLE before login; GMX's no CONDSTORE before
  login (without it, the catch-up reads flags in full: copy.md section 7).
- **Outlook and Microsoft 365** need a Microsoft sign-in (SYNC-71), which
  is not built: an address at `outlook.com`, `hotmail.*`, `live.*`,
  `msn.com`, or a domain whose MX is `*.mail.protection.outlook.com`, is
  refused at "Se connecter" in words: "Outlook et Microsoft 365 demandent
  une connexion Microsoft, que <Nom> ne sait pas encore faire."
- **The account's settings** ("Régler <compte>") say how it connects:
  "imap.fastmail.com · smtp.fastmail.com:465 · un mot de passe
  d'application, dans le trousseau", with "Modifier les serveurs" (the
  same three fields, tried before they are kept), and beside "Ranger met
  dans : Archive" (Sprint 6), "Les envoyés vont dans : Sent".
- **The link**: `find_server` answers `smtp` and its `found_by`;
  `try_sign_in` and `add_account` take `smtp` and `user`; `set_account`
  takes `imap`, `smtp`, `user` (writing.md section 12 listed `smtp`).

### 3.4 Safety

The rules stand: sending only from the outbox, on the window's `send`,
once per record; an uncertain send settled by reading, never by sending
again, and on a server that cannot be read, by asking. The gesture
session's guard gains exactly writing.md section 12's `APPEND` to
`\Sent` on a `ClientSaves` server (and the Sent folder found by name,
3.2): never `EXPUNGE`, `CLOSE`, `DELETE` of a folder there. The SMTP
guard reads every line as today, `STARTTLS` before any `AUTH`.

### 3.5 Tests

On the bench's Dovecot without the Gmail layer, with the SMTP responder
(`Smtp::start`, `SmtpTls::StartTls` on one port, `Implicit` on another;
it keeps no copy, a plain server):

| Test | What |
|---|---|
| `owl-smtp`'s `session::` and `guard::` | STARTTLS then `AUTH PLAIN`; a 587 without STARTTLS, or the upgrade cut: nothing after `EHLO`; `AUTH` before TLS never written |
| `owl-sync`'s `outbox::plain…` | `accepted`, then one APPEND to `\Sent` with its `Bcc:`; the APPEND cut after its answer: found by Message-ID, one copy (SYNC-14); `NO [OVERQUOTA]`: sent, copy pending, one APPEND once room is back (SYNC-22); a server that files its own: two copies once, `ServerSaves`, the next send without APPEND (SYNC-11); a cut after the final dot: `unknown`, nothing resent (SYNC-20); a kill at each step (`Step::OutboxMoved`) |
| `owl-imap`'s `gestures::` | `APPEND` to `\Sent` passes on a `ClientSaves` account; to INBOX, two literals, over the limit, on Gmail: never written |
| the daemon's `add_account::` and `window::` | `find_server`'s SMTP order with the test's DNS; Outlook's refusal; `set_account`'s servers tried before kept |
| the daemon's `drafts::` | `send` on a plain account; its outbox events |
| the window's `accounts::`, `writing::` | the sheet's found servers and "Modifier"; the bar's "Envoi incertain" asking at once; `shots::` |

The copy's and gestures' plain-server tests stay as they are; the
`read_only::` run gains a plain account. On a real server: the test
Fastmail account (choice 8), by hand, before any real account (CLAUDE.md's
rule, for this server too).

## 4. Flatpak (#147)

A Flatpak lets people outside Debian install it, with the desktop's
sandbox around it. Sprint 9 builds one into a **local repository** and a
single-file bundle, installed on a clean user; Flathub comes later, by the
maintainer's own hand (choice 9; section 4.7 says why).

### 4.1 What it is

- **The application id**: `io.github.mattboll.hocus-owl` (choice 10).
  Flathub's rules: "Applications using code hosting IDs must have the
  repository URL reachable" (so the repository public, section 5), and
  "A dash `-` is only allowed in the last component"
  ([requirements](https://docs.flathub.org/docs/for-app-authors/requirements))
  [V]. The desktop file, the icons, the metainfo and the window's
  `app_id` take it, in the .deb too (section 1.1).
- **`packaging/flatpak/`**: the manifest of the local repository (never
  sent to Flathub, 4.7), the AppStream metainfo (summary, description,
  screenshots of both themes, releases, the OARS rating, the MIT
  licence, `launchable`), and `build.sh`, which builds, checks and
  exports, as `packaging/deb/build.sh` does: never run in CI, never
  installed on the maintainer's own session by an agent.
- **Built from source** in `org.freedesktop.Platform` 26.08's SDK (iced
  draws itself: no GTK runtime needed), the crates vendored offline by
  `flatpak-cargo-generator.py` (flatpak-builder-tools, MIT [V]). Rust
  1.99.1 is our pin; the SDK's `rust-stable` extension still ships 1.98.0
  (its 1.99 update unmerged since 2026-10-01) [V], so until it moves the
  local build fetches our toolchain at build time, which a local
  `flatpak-builder` allows and Flathub would not.
- **The five programs** in `/app/libexec/hocus-owl/`, `hocus-owl` the
  command (`flatpak run io.github.mattboll.hocus-owl` opens the window).

### 4.2 Its permissions

| `finish-args` | Why |
|---|---|
| `--share=network` | IMAP and SMTP |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`, `--device=dri` | the window (Flathub's linter refuses X11 without `ipc`) |
| `--talk-name=org.kde.StatusNotifierWatcher` | the owl in the tray; the item registers under its connection's unique name, not `org.kde.StatusNotifierItem-<pid>-1` (no `--own-name`), as ksni does "in some sandboxed environments (e.g., flatpak)" [V] |
| `--talk-name=org.gnome.OnlineAccounts` | GNOME's accounts where they exist; Geary, Evolution, Planify and Errands have it on Flathub [V: their manifests]; no written policy either way |
| `--talk-name=org.a11y.Bus` | screen readers: Flatpak proxies the accessibility bus, but `accesskit_unix` asks `org.a11y.Status` on the session bus whether to start [V: its source; ?: that the name is needed] |

Nothing else: no home folder, no `org.freedesktop.secrets`, no
`org.freedesktop.Notifications`, no `org.freedesktop.Flatpak` (refused
on Flathub [V]). The portals answer the rest, without a permission:

| Portal | For |
|---|---|
| Secret | the keyring: oo7 detects the sandbox and keeps a file keyring under `~/.var/app/<id>/data/keyrings/`, encrypted with the portal's per-application secret ([oo7](https://github.com/linux-credentials/oo7/blob/main/client/README.md)) [V]; foundations section 7's rule holds (no plain file) |
| Notification | daily-use.md section 1's notifications: `AddNotification` with `buttons` and `default-action`, `RemoveNotification` to withdraw one ([Notification portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Notification.html)) [V]; a second backend in `src/notify/`, chosen when sandboxed (choice 11). Flathub marks an app that uses the bus name directly "potentially unsafe" [V] |
| OpenURI, FileChooser | links and files, as today |
| Background | starting with the session (4.4) |
| Flatpak (`Spawn`, `CreateUpdateMonitor`) | the reader's sandbox (4.6), updates (4.5); `org.freedesktop.portal.*` needs no `talk-name` [V] |

### 4.3 Inside the sandbox

- **Paths**: the XDG folders are the sandbox's
  (`~/.var/app/io.github.mattboll.hocus-owl/{config,data}`), so the code
  is unchanged; but only `$XDG_RUNTIME_DIR/app/<id>/` is shared between
  the app's instances [V], so the socket and `handover.json` go there when
  sandboxed (`owl_config::Paths`, `/.flatpak-info` present). A .deb's
  copy and secrets are not seen from the Flatpak: one or the other.
- **The MCP server**: `flatpak run --command=hocus-owl
  io.github.mattboll.hocus-owl mcp --agent NAME`, stdin and stdout passed
  straight through (`flatpak run` ends in `execvpe(bwrap…)`) [V]; the
  README gives that line beside the .deb's.
- **GNOME's accounts**: read as today through the bus name; "L'ajouter
  aux comptes en ligne" cannot start GNOME's Settings from the sandbox
  (that needs `org.freedesktop.Flatpak`): the sheet says where to add it
  ("Paramètres, Comptes en ligne") and waits for it, as today. On a
  desktop without them, a Gmail account takes an app password (section
  2), kept by the Secret portal.
- **`mailto:`**: the exported desktop file's `Exec` becomes `flatpak run
  … %u` by itself [V]; `MimeType=x-scheme-handler/mailto;` as in the .deb.

### 4.4 Starting with the session

No user unit in the sandbox (the session bus is filtered; `StartUnit`
would need `org.freedesktop.systemd1`). The window, at its first start
in a Flatpak, asks the Background portal: `RequestBackground` with
`autostart` true, `commandline` `["hocus-owl-daemon", "--session"]` and
its reason ("Pour relever le courrier et garder la chouette dans la
barre, fenêtre fermée."); the portal writes the autostart entry itself
([Background portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Background.html))
[V]. `--session` finds no service manager and is the background process
(daily-use.md section 3.9). **Refused**: the portal stops a window-less
app found running twice without the permission [V: its source], so the
background process lives only while a window is open; the window's
banner says it once: "Le bureau refuse que <Nom> tourne fenêtre fermée :
le courrier n'est relevé que pendant qu'elle est ouverte." Turning it
off later is the desktop's, as with the .deb (daily-use.md, choice 6 of
sections 2 and 3).

### 4.5 Updates

`flatpak update` deploys a new commit beside the running one; the
sandbox keeps the old `/app`, so the program file never changes there,
and re-`execve`ing it would run the old version again [V: flatpak's
`flatpak-dir.c`]. When sandboxed, the background process asks the
Flatpak portal for an update monitor (`CreateUpdateMonitor`); its
`UpdateAvailable` with a `local-commit` other than the `running-commit`
(an update installed; the portal polls every 30 minutes [V]) starts
Sprint 8's sequence (daily-use.md section 3.4: the drain, `upgrading`,
the windows, the notifications handed over), whose last step is `Spawn`
with `LATEST_VERSION` (flag 2) of `hocus-owl-daemon`, the lock's
descriptor passed in `fds`, instead of `execve`; then the old one ends.
A window on `upgrading` does the same for itself.

### 4.6 The reader's sandbox

Flatpak refuses every sub-namespace inside an app: `unshare`, `clone`
with `CLONE_NEWUSER` and `mount` answer `EPERM` [V: `flatpak-run.c`], so
the reader's own `unshare(CLONE_NEWUSER | CLONE_NEWNET)` fails there.
When sandboxed, the window starts `hocus-owl-reader` (and the background
process `hocus-owl-extract`) through the Flatpak portal's `Spawn` with
flags `SANDBOX` (4) and `NO_NETWORK` (8), plus `WATCH_BUS` (16) so it
ends with its parent; its standard input and output passed as
descriptors; no `sandbox-flags` (no display, no bus, no files: what it
reads comes on stdin) [V: `org.freedesktop.portal.Flatpak.xml`, version
8]. Without `NO_NETWORK` the sub-sandbox keeps the network [V]: a test
checks the flag. WebKitGTK starts its web processes the same way
(`Sandbox | NoNetwork`) [V]. The reader's `ready` says `sandbox:
"flatpak"`; `hocus-owl status` counts it as confined.

### 4.7 Flathub, or not in this sprint

- **Flathub's generative-AI policy** (2026): "Flathub manifests must not
  contain AI-generated or AI-assisted content"; "Submitters must
  disclose any AI-generated code, documentation, packaging"; "Reviewers
  may reject a submission, including without further review"; "AI tools
  or agents must not open or automate Flathub submission pull requests"
  ([requirements](https://docs.flathub.org/docs/for-app-authors/requirements))
  [V]. hocus-owl's code is written by agents: its Flathub manifest would
  have to be written and submitted by the maintainer's own hand, and the
  code disclosed. Of the last 100 submissions closed (17 to 26 November
  2026), 45 carried the label "AI Slop" and 29 "too-new" [V: counted with
  `gh`].
- "Applications that have only existed for a very short period of time
  will generally not be accepted" (same page) [V]: the repository is
  public only from this sprint.
- The rust extension's 1.98 (4.1) would also stop a from-source build
  there today.

So Sprint 9's Flatpak is the **local repository** and a bundle
(`flatpak build-bundle`) that he may attach to a release; Flathub is his
decision and his hand, later (choice 9).

### 4.8 Tests

- **In CI**, nothing Flatpak-specific runs (no `flatpak-builder` there);
  what the code does differently when sandboxed is tested with fakes on
  the bench's bus: a fake `org.freedesktop.portal.Flatpak` that records
  `Spawn`'s flags and descriptors and runs the program itself, and
  sends `UpdateAvailable` on demand; fake Background, Notification and
  Secret portals; `OWL_TEST_SANDBOX=flatpak` standing for
  `/.flatpak-info`. Tests: the window's `reader::flatpak…` (flags 4, 8
  and 16, never without 8), the daemon's `upgrade::flatpak…` (the
  sequence ends in `Spawn` with flag 2 and the lock's descriptor, no
  `execve`), `notify::portal…` (Sprint 8's notification tests through the
  portal's fake), `session::background…` (the request; a refusal's
  banner), `owl-config`'s paths when sandboxed.
- **`packaging/flatpak/build.sh`**, on the maintainer's machine:
  `flatpak-builder-lint` on the manifest and the repository,
  `appstreamcli validate` on the metainfo.
- **The maintainer's acceptance**: installed from the local repository
  on a clean user (section 7); `hocus-owl status` (through `flatpak
  run`) says the reader is confined by the Flatpak's sandbox, without
  network.

## 5. The public repository (#146)

### 5.1 In order

1. The name: Hocus Owl, so the repository keeps its name; "Hocus Owl"
   checked by hand in the trademark registers (section 10).
2. Every commit and every text GitHub will show scanned (5.2), each
   finding handled (5.3).
3. The README for people who install it, `CONTRIBUTING.md`,
   `SECURITY.md`, the issue templates (5.4); the third-party licences
   with the packages (5.5).
4. The scan run once more on the final history; then **he** makes it
   public. CI then runs on GitHub's public runners as it is (free
   minutes on public repositories).

### 5.2 The scan

On a mirror clone (`git clone --mirror`), which also takes the pull
requests' heads (`refs/pull/*`) that a plain clone leaves out:

- **Secrets**: `gitleaks git --log-opts="--all" --redact` (MIT; "feature
  complete" now, security fixes only; its author's successor Betterleaks
  is MIT too [?]), its default rules plus ours (`.gitleaks.toml`: Google
  client secrets and refresh tokens, app-password shapes). trufflehog
  (AGPL-3.0, run, not linked) only with `--no-verification`: its checks
  would send what it finds to the provider. detect-secrets reads the
  current files, not the history: not used.
- **Addresses**: every blob of every commit and the commits' metadata
  and messages, by a script of ours (`packaging/scan-addresses.sh`):
  `git rev-list --objects --all`, each blob once, a regular expression
  for addresses, those in `example.com`, `example.org`, `example.net`
  and `.example` left out; then authors and committers, messages, tags.
  `.eml` fixtures are decoded first (base64 and quoted-printable bodies
  hide addresses from a plain search). **The maintainer's address is
  allowed in two places only** (choice 12): as a commit's author or
  committer, and in the package's `Maintainer:` field
  (`packaging/deb/build.sh`); anywhere else it is a finding. The script
  reads it from `git config user.email` when it runs, so no address is
  written in the allowlist.
- **What becomes public with it**: issues, pull requests, their comments
  and reviews (`gh api --paginate`, the same two scans), and the Actions
  runs and logs ("will be visible to everyone", GitHub's
  [visibility page](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility)).
- **After the flip**, GitHub's own secret scanning runs on public
  repositories for free, over "your entire Git history on all branches",
  and reports partners' secrets (Google's included) to the provider
  ([about secret scanning](https://docs.github.com/en/code-security/secret-scanning/introduction/about-secret-scanning))
  [V]: our scans come first, not after.

A first pass for addresses, on 2026-11-27, by domain only (no secret
scan yet: gitleaks is not installed here):

- every commit's author and committer address is the maintainer's work
  address (GitHub's own for merge commits), and the package's
  `Maintainer:` field holds it too: both kept, past and future (choice
  12);
- invented addresses at real domains: about 25 local parts at
  `gmail.com` and `googlemail.com` (the dots rule's tests, the bench, the
  docs), a Message-ID at `gmail.com` in a test, `acme.fr`, `x.com`,
  `x.org` and `y.org` in pitfalls-content.md's examples, and a `.click`
  domain in the mockup's phishing mail, against CLAUDE.md's rule
  ("addresses in `example.com` and `.example`"). The maintainer reads the
  list the script prints against his own addresses and the test
  account's; none is written here.

### 5.3 What a finding leads to

- **A secret**: revoked or rotated at its provider first; then GitHub's
  advice holds: once rotated, a rewrite "may not be warranted"
  ([removing sensitive data](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository))
  [V].
- **A real person's address** (the test account's, anyone's, his own
  anywhere but the two allowed places): history rewritten. A rewrite on
  GitHub leaves the old commits in the
  read-only `refs/pull/*`, reachable "via their SHA-1 hashes in cached
  views", which only GitHub Support removes, at its discretion (same
  page) [V]. So a rewrite means **a new repository** from the rewritten
  history (`git filter-repo`, MIT, `--replace-text` and `--mailmap`),
  pushed without `refs/pull/*`; the pull requests and issues stay in the
  old, private one, and the "(#178)" in messages point nowhere there.
  With nothing serious, the repository is flipped as it is, its pull
  requests and issues kept (choice 13).
- **Invented addresses at real domains**: replaced at the head
  (`.example`, or `gmail.com` kept only where Gmail's dots rule needs
  Gmail's domain, with local parts no one could own, listed in the scan's
  allowlist); the old ones stay in history, belonging to no one we know.

### 5.4 What a newcomer reads

- **README**: what it is and what it never does (needs §6, in four
  lines), its state ("beta"), installing (the Flatpak, the .deb),
  signing in (GNOME's accounts, an app password for Gmail elsewhere, another server;
  what each needs), the MCP line, building from source, the licence. In
  English, with one screenshot per theme.
- **CONTRIBUTING.md**: how work goes here (an issue, a spec before code,
  tests, the commit format), what is not taken (AI in the client,
  sending or deleting by agents), CLAUDE.md for agents.
- **SECURITY.md**: report through GitHub's private vulnerability
  reporting, not an issue; what counts (anything that sends, deletes, or
  leaks mail or a token).
- **Issue templates**: a bug ("what happened, what you expected,
  `hocus-owl status`'s output", and "never paste a mail, an address or a
  token"), an idea (the need, not the solution).

### 5.5 Third-party licences

`cargo about` (MIT OR Apache-2.0, run, not linked) writes the licences of
every crate built into the five programs, from `deny.toml`'s accepted
list, into one `THIRD-PARTY.md`: in `/usr/share/doc/hocus-owl/` in the
.deb (beside today's `copyright`, which names the reader's MPL and LGPL
crates) and `/app/share/licenses/<app id>/` in the Flatpak. Built by the
packaging scripts, never committed (it follows `Cargo.lock`).

### 5.6 Tests

The two scans as one script, run before each pull request to `main`
from now on and in CI (gitleaks's release binary, MIT; the address
script): a new secret or a new address outside the allowlist fails the
job. The README read by the maintainer as a newcomer would, from a clean
user (section 7).

## 6. Motion and polish (#149)

### 6.1 What moves

The mockup's motion, now in the window: quick, for one purpose each
(saying where a thing went or came from), never on the text being read.

| What | How | Time |
|---|---|---|
| A row leaving (Ranger, Plus tard, Corbeille, a fold read and archived) | slides 32 px right and fades, then its height closes | 280 ms, ease-in |
| A fold archived whole | its rows fold up, then the fold leaves as a row does | 160 ms, then 300 ms |
| A row arriving (new mail, an undo bringing it back) | drops 8 px and fades in; its background glows in the account's colour, then fades | 320 ms; the glow 1.2 s |
| A row coming back (Plus tard's return) | slides in from the right, the same glow | 300 ms |
| A sheet | fades in, rising 4 px | 180 ms |
| A toast, an outbox bar | rises 10 px and fades in | 200 ms |
| A toast's or a held send's countdown | a line shrinking over its time | 10 s |
| "Envoi incertain, vérification…" | its dot breathes | 1 s, repeated |

Nothing else moves: not the reader's scroll, the composer, the
sidebar, the tray (whose dot changes at once).

### 6.2 Reduced motion

The window follows the desktop: the Settings portal's
`org.freedesktop.appearance` `reduced-motion` (1: reduced), added in
xdg-desktop-portal 1.21 (January 2026,
[portal's Settings](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html))
[V], read at start and followed live (`SettingChanged`), as
`color-scheme` is today (`owl-window/src/portal.rs`); without that key,
`org.gnome.desktop.interface` `enable-animations` false through the same
portal; without either, motion on.

With reduced motion **nothing moves**: every change shows its end at
once (a row gone, a sheet there); the countdown's line stays still and
the outbox bar's "Part dans 7 s" counts in text, once a second (choice
15); the
breathing dot is still; a spinner is a still "…". Its words and its
order are the same.

**Hocuspanda** has its own reduced-motion setting
(`appearance.reduced-motion`), but its portal backend serves only
`color-scheme`, `accent-color` and `contrast` today
(`hocus-compositor/src/appearance/portal.rs`): a Hocuspanda ticket to
serve `reduced-motion` too, outside this repository, so his desktop's
switch reaches the window.

### 6.3 How

iced 0.14's `iced::animation::Animation` (on `lilt` 0.8, already in
`Cargo.lock` through iced), driven by `window::frames()` only while
something moves: at rest, no frame is drawn (no idle CPU). The times and
curves in one place, the kit's `ui::motion`, on the monotonic clock. The
list's virtual rows animate their offset and height; an undo during a
leave reverses it from where it is.

### 6.4 The polish pass

Every screen against the mockup, in both themes and both languages:
`shots::` regenerated and put beside the mockup's views, each difference
either fixed or listed in the pull request with why (iced's limits, such
as Sprint 7's dashed borders).

### 6.5 Tests

The window's `motion::`, on a test clock: a leaving row's offset at 0,
140 and 280 ms; an undo halfway; no frame subscription at rest; with
`reduced-motion` 1 from a fake portal on the bench's bus, the end state
in the first frame and no frame subscription at all; the key changed
while open, followed. `shots::motion` writes a sequence of frames (16 ms
apart) of S39's steps, both themes, assembled into the screen recording
the maintainer approves.

## 7. Acceptance and cleanup (#135)

The sprint's last lot:

- **`docs/acceptance/sprint-9.md`**, in French, the maintainer's steps:
  the name in the window, the tray, a notification and the launcher; the
  Flatpak installed from the local repository on a clean user (section
  4.7); on that user, with no GNOME accounts, the Gmail test account added
  with an app password (section 2), its copy, reading, a gesture and a
  send to itself, the reader still without network, then an update; the
  Fastmail test account added, read, a mail archived, a reply sent to
  himself and its copy in Envoyés; the desktop's reduced motion on, then
  off; the public repository read as a newcomer, from its README.
- **`CLAUDE.md`**: the new tests (`outbox::plain…`, `motion::`, the
  Flatpak's fakes and `OWL_TEST_SANDBOX`), the link's new fields, the
  Flatpak's build, the scans.
- **The cleanup pass** over the sprint's diff, before the pull request to
  `main`.

## 8. The mockup: its "Au Sprint 9" view

A new view, **"Au Sprint 9"**, after "Au Sprint 8": Sprint 8 plus this
spec (Sprint 7's writing as built, Sprint 8's notifications and owl). Its
scenarios, in a new group "Ouvrir (Sprint 9)":

- **S36 "Son nom"**: Hocus Owl in the header's tooltip, the owl's
  tooltip, a notification and its entry in the bell, the desktop's
  launcher. The folders' paths keep `hocus-owl`.
- **S37 "Un serveur de courrier"**: the sailing club's account at
  Fastmail, on the club's own domain: "Un serveur de courrier" with its
  two servers found from the address and "Modifier", Fastmail's app
  password; the inbox; Ranger; a reply sent ("Envoyé à 8:52 · copié dans
  Envoyés"); an uncertain send asking at once; an address whose mail is
  at Microsoft, refused in words; its settings ("Modifier les serveurs",
  "Les envoyés vont dans : Sent"); last, a Gmail address on a desktop
  without GNOME's accounts: the same sheet, Gmail's app-password words,
  `imap.gmail.com · smtp.gmail.com:465`.
- **S38**, taken out of Sprint 9 (2026-11-27): our own Google sign-in,
  marked "plus tard" in the switcher, its text saying what replaces it.
- **S39 "Le mouvement, et le calme"**: four mails read and archived,
  undo, a mail arriving, a sheet, a send held; then "Le bureau :
  mouvement réduit" (said in the desktop's bar): the same steps, nothing
  moves, the countdowns still.

S3's "Un serveur IMAP" shows Sprint 9's sheet in this view. Links:
`#s=37&v=s9&t=light&do=0,1` (a scenario, the view, the theme, its
steps); `&rm` reduced motion; `&desk` the desktop alone (for
screenshots). The mockup stays in French, as every view does; the
English words are the catalogue's.

## 9. Left for later

| What | When |
|---|---|
| Our own Google sign-in (#16) and Google's verification (9.1) | when the maintainer decides, outside Sprint 9 |
| Outlook and Microsoft 365 (a Microsoft sign-in) | when asked |
| Proton Mail (its Bridge, a local IMAP server) | when asked |
| Drafts on the server, for every account | Sprint 10 |
| The Flathub submission (choice 9) | the maintainer's, by his own hand, after the public repository |

### 9.1 Our own Google sign-in (#16): what was found

Taken out of Sprint 9 on 2026-11-27 (choice 3). What this spec found,
kept for when it comes back (read on 2026-11-26 and 27; [V] read on the
page, [?] a secondary source):

- **The flow**: a "Desktop app" client, a loopback redirect, PKCE S256,
  the system browser; Google calls the loopback "the recommended
  mechanism" for desktop apps, custom URI schemes and copy and paste
  being gone ([native apps](https://developers.google.com/identity/protocols/oauth2/native-app))
  [V]. Desktop apps "are public clients"; the client secret of an
  installed app "is obviously not treated as a secret"
  ([OAuth 2.0](https://developers.google.com/identity/protocols/oauth2))
  [V]; GNOME's accounts ship theirs in their source
  (`meson_options.txt`) [V]. IMAP and SMTP take only
  `https://mail.google.com/`, a restricted scope.
- **Before verification**: *Testing*, up to 100 listed testers, each
  authorisation ending after 7 days; *in production unverified*, 100 new
  users for the project's whole life, never reset; *Personal mode* (new
  in 2026), no review, no cap and no expiry, but only for the Google
  account that created the project, a one-time choice
  ([support 15549945](https://support.google.com/cloud/answer/15549945))
  [V]; *Internal*, no review nor cap, for one Workspace organisation's
  accounts only
  ([support 13464323](https://support.google.com/cloud/answer/13464323))
  [V].
- **Verification**: domains verified in Search Console, a homepage and a
  privacy policy on a domain he owns, Google's "Limited Use" sentence, an
  unlisted demo video; about six weeks, "not guaranteed"
  ([restricted scopes](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification),
  [FAQ](https://support.google.com/cloud/answer/13463817)) [V]; a desktop
  client waited "almost two months"
  ([Flectar Mail #114](https://github.com/flectar/mail/issues/114)) [V].
- **The yearly assessment (CASA)**: Google's help centre asks it of every
  restricted-scope app, every 12 months
  ([support 13465431](https://support.google.com/cloud/answer/13465431))
  [V], though its Gmail scope page still says "If you store restricted
  scope data on servers (or transmit)"; local desktop clients were asked
  for it (Flectar Mail, October 2026: "This includes local client
  applications"; [Mimestream](https://mimestream.com/blog/casa-verified);
  MailMate, 2024) [V]. Google charges nothing; labs charge per client id,
  about 500 to 3,000 USD a year at the lower level
  ([Secusy](https://www.secusy.ai/blog/google-casa-assessment-cost)) [?].
  This answers pitfalls-sync.md's open question 13. The policy also asks
  tokens and data on portable devices "encrypted at rest" (decision 0004
  leaves the latter to the user's disk) [V].
- **A risk on the scope**: Google's FAQ keeps `https://mail.google.com/`
  for apps that "immediately and permanently delete threads and messages,
  bypassing Trash", and its XOAUTH2 page asks to "show full utilization"
  of it ([XOAUTH2](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol))
  [V]; hocus-owl never deletes mail for good, by rule. The Gmail API's
  scopes are restricted too.
- **The maintainer's answers for then** (2026-11-27): offered only where
  GNOME's accounts are absent (choice 4); the client's id and secret in
  the repository (choice 5). Hocuspanda decides its own Google project
  later (choice 6).

## 10. Outside the repository

What the sprint waits on that is not code (the tickets say which lot):

| What | Whose |
|---|---|
| A Fastmail test account, with an app password (choice 8) | the maintainer |
| An app password for the Gmail test account (its 2-Step Verification on), for section 2's acceptance | the maintainer |
| "Hocus Owl" checked by hand in the trademark registers (EUIPO, INPI) before the repository is public | the maintainer |
| `flatpak` and `flatpak-builder` on his machine, and a clean user to install on | the maintainer |
| Reading the address scan's list against his own addresses and the test account's; making the repository public | the maintainer |
| Hocuspanda's portal serving `reduced-motion` (section 6.2) | a Hocuspanda ticket |

## Settled here, and why

Technical choices the spec makes, said so the maintainer can disagree:

1. **A plain server's Sent found by name** when no `\Sent` is announced,
   never created (3.2): the same rule as the archive folder, minus the
   creation, which would hide sent mail from the phone.
2. **`AUTH PLAIN` only** on plain servers: every submission server that
   answered on 2026-11-27 offers it (Fastmail, Posteo, GMX, Yahoo,
   iCloud, Infomaniak, Free, La Poste); `LOGIN` would be a second path
   for no account we know.
3. **Outlook refused in words** at "Se connecter", rather than a
   password refused by the server, which would send him hunting for the
   wrong cause.
4. **The Flatpak built from source in the freedesktop runtime**, our
   pinned Rust fetched at build time until the SDK's extension carries
   it: binaries built on Debian testing could need a newer glibc than the
   runtime's.
5. **In the Flatpak, the reader and the extractor through the portal's
   `Spawn`** with `NO_NETWORK`: the only sub-sandbox Flatpak allows, and
   WebKitGTK's way.
6. **Updates in the Flatpak through the update monitor**, not the
   `/app/.updated` marker flatpak writes: the monitor is documented, the
   marker is not; 30 minutes late at worst.
7. **The licences with `cargo about`**, generated by the packaging
   scripts, never committed.
8. **The scans with gitleaks and our own address script**; trufflehog
   only without verification, which would send what it finds to the
   providers.
9. **Motion through iced's `Animation`**, frames requested only while
   something moves.

## Choices, confirmed

The maintainer's answers of 2026-11-27.

1. **The name**: Hocus Owl.
2. **What a new name renames**: does not arise; nothing technical moves.
3. **Signing in where GNOME's accounts are absent**: an app password
   only; our own Google sign-in (#16) leaves Sprint 9 (section 9.1).
4. **Our Google button beside GNOME's accounts**: moot now; when it
   comes, only where GNOME's accounts are absent.
5. **The Google client's id and secret**: moot now; when it comes, in the
   repository.
6. **Google projects with Hocuspanda**: set aside; Hocuspanda decides
   its own later.
7. **Providers**: any standard IMAP and SMTP server with a password; the
   app-password words for Gmail, Fastmail and iCloud.
8. **The non-Gmail test account**: Fastmail, created by the maintainer.
9. **Flatpak**: a local repository and a bundle in this sprint; Flathub
   later, by his own hand.
10. **The application id**: `io.github.mattboll.hocus-owl`.
11. **Notifications in the Flatpak**: through the portal.
12. **His work address**: kept everywhere, in past and future commits and
    the package's `Maintainer:`; the address scan allows it there and
    nowhere else.
13. **Making it public**: the repository as it is, when the scans find
    nothing that cannot be rotated.
14. **An "À propos" window**: none.
15. **Reduced motion's countdowns**: still; the outbox bar's seconds
    count in text.
