# Sprint 8: daily use

Status: **draft, in part**. Section 1, **Notifications** (#139): its
choices are the maintainer's (2026-11-24, "Choices, confirmed" at the
end). Sections 2, **The package** (#137), and 3, **Starting with the
session, and after an upgrade** (#138), one lot: proposed, their
decisions the maintainer's (2026-11-25), the rest in "Choices to
confirm". The sprint's other sections (quiet hours and focus for S11, a
sign-in that expires for S4, pruning the journal and the change feed)
come with #136, with the mockup's "Au Sprint 8" view and the sprint's
tickets.

The reference for section 1 is the mockup
([mockups/index.html](../../mockups/index.html)): its "Complète (v1)"
view, scenario S5's steps and S32's account sheet. Built on
[window-reading](window-reading.md) (the tray, an account's three modes,
the window's link), [triage](triage.md) (gestures, the journal, undo,
Plus tard, important) and [copy](copy.md) (keeping up), which it extends
and does not redesign. Needs §2 (B1), §4 (S3, S5–S9), §5 ("Notifications").

## 1. Notifications

One desktop notification for an important mail, through the freedesktop
Notifications interface on the session bus, sent by the background
process (the one long-lived process: the window comes and goes). No AI
and no reason label (needs §3, §4): a notification says who writes and
the subject, nothing about why it matters. Once the user looks at his
mail, hocus-owl closes its own notifications, so the desktop's bell
keeps only other applications' (S5).

| Scenario | What this section gives it |
|---|---|
| S3 | An on-demand account never notifies |
| S5 | A person writes to him directly: one notification; closed by hocus-owl once he looks |
| S6, S8, S9 | Forge mail, CI, automated mail, a comment on his merge request: no notification |
| S7 | A mail the assistant marks important notifies when it is marked |
| S11 | Quiet hours hold them back: #136 (meanwhile, the desktop's do-not-disturb) |

### 1.1 Which mail notifies

A **conversation** notifies when, in an account whose mode is "Me
prévient" (`presence = "notify"`), all of these hold:

1. **It becomes important while unread in the inbox.** Either a message
   arrives, unread, in the inbox (`\Inbox` on Gmail, INBOX elsewhere) of
   a conversation that is important; or a conversation whose newest
   inbox message is unread becomes important. Important is triage.md
   section 9's and nothing more: a person writes to him directly (he is
   in To, the sender is not him, the message is not automated:
   window-reading.md section 5's `direct` fact), or the agent's mark
   (`Marqué important`), set through MCP or seen on the server. Automated
   mail is never important by itself (S6, S8, S9): forge and CI mail
   fold and stay quiet, and notify only once the assistant marks them
   (S7). A suspect mail never notifies, marked or not.
2. **It is new to hocus-owl.** The message was stored by keeping up
   (copy.md section 7), not by the account's first copy; its
   `INTERNALDATE` is less than 24 hours old, so a week away does not
   bring a week of notifications (the tray's dot says what is new).
3. **It has not notified yet.** Each message notifies once, ever: the
   store keeps it (section 1.9). A restart, the phone flipping a flag,
   or a conversation leaving and coming back never notify it again.
4. **The window does not show it.** None while a window is focused on
   that account: the row arrives in its list instead. A window on
   another account, behind other windows or minimised does not count.
5. **Nothing holds it back.** Quiet hours and focus (S11) are #136's;
   until then, the desktop's own do-not-disturb applies (the server keeps
   the notification in its bell without a bubble).

Never: an account "Dans la fenêtre seulement" or "À la demande" (S3);
mail in Sent, Drafts, the Trash, spam, a fold; Gmail's own snooze
bringing a mail back (S15: an old message, rule 2). A Plus tard return
(triage.md section 8) notifies like an arrival when its conversation is
important, and not otherwise.

### 1.2 One per conversation, grouped when many come at once

- **One notification per conversation.** A new important message in a
  conversation that has a notification open replaces it
  (`replaces_id`), naming the newest sender.
- **Many at once.** When one pass over an account (a start, a resume,
  the network back) would notify **more than three** conversations, it
  sends one notification for the account instead: summary "Travail : 5
  mails importants", body the first three senders ("Gérard Lenoir,
  Sophie Garnier, Hélène Vauquois et 2 autres"), no buttons (a gesture
  on mail not yet seen is not offered), its click opening the account's
  inbox. Its conversations' own notifications, if any, are closed.
- **Accounts apart** (needs §3): a notification names one account; none
  mixes two.

### 1.3 What it shows

What the desktop may show on a lock screen or a shared screen is the
desktop's to decide (GNOME and KDE each have a lock-screen setting;
hocus-owl cannot know whether the screen is locked or shared). So a
notification holds what a glance across the room may see: who writes,
and the subject. Never the text, a snippet, an address or an
attachment's name.

| Field | Value |
|---|---|
| `app_name` | `hocus-owl` |
| `replaces_id` | the conversation's open notification, else 0 |
| `app_icon` | empty; hint `image-data`: the tray's owl (48 px, window-reading.md section 11's pixmap) on the account's colour |
| `summary` | the sender's display name, else the address's domain; then " · <account's name>" when two or more accounts notify ("Gérard Lenoir · Travail") |
| `body` | the subject as the list shows it, cut at 120 characters, its `<` `>` `&` escaped (servers may read markup); **empty for a conversation set apart** (S33's verdict, whatever the agents' setting): a mail holding a password shows its sender only |
| `actions` | `default` (the click on the notification), `later` "Dans 3 h", `archive` "Ranger"; none when the server lacks the `actions` capability |
| hints | `category` `email.arrived`; `urgency` 1 (normal); `transient` false (it stays in the bell until hocus-owl closes it); `desktop-entry` `hocus-owl` once the package installs it (section 2.3) |
| `expire_timeout` | -1: the server's own |

The grouped one (section 1.2) has the same icon and hints; its summary
and body are said there.

### 1.4 Its click and its buttons

- **A click** (`default`): the window opens on that conversation, as the
  tray's Activate does (window-reading.md sections 2 and 11): a
  connected window is told `show {account, conversation,
  activation_token}`; with none, `hocus-owl-window --account ID
  --conversation ID` is started with `XDG_ACTIVATION_TOKEN` set. The
  token is the one the server's `ActivationToken` signal gives just
  before `ActionInvoked` (Notifications 1.2), so a Wayland compositor
  lets the window take the focus. Opening marks it read, as any opening
  does (triage.md, confirmed choice 10). The window, now in front on that
  account, closes the account's others (section 1.5).
- **"Dans 3 h"** (`later`): the user's Plus tard to three hours from
  the click, to the minute (11:52 at 8:52). A notification has no menu:
  one time, said on its button. The label is the day of that time:
  `Plus tard/<tomorrow>` once it passes midnight (a click at 21:30 comes
  back tomorrow 0:30), as the picker's chooser does (triage.md section
  8).
- **"Ranger"** (`archive`): "Lire et ranger" (triage.md, confirmed
  choice 9: it reads and archives).
- Both are **the user's own gestures**, as if made in the window: one
  journal record each, written by the background process's writer
  before anything is sent, sent by the sender, waiting offline as any
  gesture (triage.md sections 2–4). They act on the messages the
  notification showed, never "the conversation now": a message arrived
  since stays in the inbox (as a fold's "Lire et ranger", triage.md
  section 7).
- **Their undo.** The server closes the notification when its button is
  pressed; hocus-owl then sends a short one: "Revient à 11:52" (or
  "Revient demain 0:30" past midnight) or "Lue et rangée", the subject as body, one button **"Annuler"**,
  `transient` true (never in the bell), closed by hocus-owl after 10
  seconds (the toast's time). "Annuler" undoes that record (triage.md
  section 5's undo, the record named, not "the latest"); after the 10
  seconds, `z` in the window undoes it like any gesture.
- **Dismissed** (the server's ✕) or expired: nothing. The mail stays
  unread; the tray's dot stays (#132).

### 1.5 When hocus-owl closes its own

`CloseNotification` for each notification it sent in this run and still
holds:

- **When he looks at an account's mail**: a window comes to the front
  on that account (focused), or, in a focused window, he switches to that
  account, or he clicks one of its notifications (which opens it). That
  account's notifications are closed (S5: the bell keeps only what he has
  not looked at yet); the other accounts' stay until each is shown.
- **When a conversation no longer needs him**: read, archived, put to
  later or in the Trash, here, by an agent or on the phone (seen by
  keeping up); no longer important (the mark removed).
- **When an account stops notifying**: its mode changed, or removed.
- **When the background process stops** (SIGTERM, before it exits).

`NotificationClosed`, whatever its reason, drops the id from the table.
Ids live in memory only: after a crash, notifications left over stay
until the user dismisses them, because an id is valid for the server's
session only, and closing a stale one could close another
application's. hocus-owl never closes an id it did not get in this run.

### 1.6 With the tray (#132, #133)

- **"He looked"**: a window shown and focused ends the tray's "new"
  (#132: the dot says new mail since the window was last shown, red when
  one of them is important), and closes the notifications of the account
  it shows (section 1.5). Another account's notifications stay in the
  bell until that account is shown, though the dot has gone out: the
  sidebar's red count says them meanwhile. An important mail notifies
  unless the window was in front on its account or something held it
  back (section 1.1, rules 4 and 5).
- **The owl's click** (#133): showing the window counts as looking;
  closing it closes nothing, and while it is closed, new important mail
  notifies again.
- The tray's Activate opens the account with an important mail (section
  11); a notification's click opens its own conversation.

### 1.7 The account's setting: "Me prévient"

"Ce compte" (window-reading.md sections 8 and 9, `presence`) keeps its
three modes; "Me prévient" now means the tray's dot **and** these
notifications, the two others neither. In the account's sheet (and the
add sheet), the line under "Me prévient" becomes "le point de l'icône
dit quand il y a du nouveau, rouge quand c'est important ; et une bulle
pour chaque mail important" (the mockup's), and Sprint 5's note "les
bulles : Sprint 8" goes. No new setting and no new key: `presence =
"notify"` says it. Leaving "Me prévient" closes the
account's open notifications.

### 1.8 The window's side, on the link

Protocol 1, additions only:

| Request or event | What it does |
|---|---|
| `window_state {focused, account}` | sent by the window when its focus or its current account changes (iced's window focus events); the daemon keeps the last per window connection, a window gone counting as unfocused. `focused: true` is "he looked" at `account` (section 1.6), and so is a new `account` while focused |
| `show {account?, conversation?, activation_token?}` | the event gains a conversation to open and the compositor's token |

The window takes `--conversation ID` beside `--account ID`, and passes
`XDG_ACTIVATION_TOKEN` to its toolkit when started with one.

### 1.9 The background process's side

- **`src/notify.rs`** in `owl-daemon`, a zbus proxy for
  `org.freedesktop.Notifications` at `/org/freedesktop/Notifications`, on
  `DBUS_SESSION_BUS_ADDRESS` as the tray. It follows the name's owner
  (`NameOwnerChanged`): with no server, nothing goes out and nothing is
  queued (the dot says it); a server that appears gets what comes after.
  `GetCapabilities` is read at each new owner.
- **What to notify** is decided on the event loop from owned values the
  writer hands it after each commit that stores or changes inbox
  messages (the same pass as the tray's recount, at most once a second);
  the writer records `notified_at`. Its state (the open ids, per
  conversation and account) lives on the event loop.
- **The store**: migration 0010 adds `messages.notified_at` (UTC); the
  migration sets it on every message already stored, so the first start
  after the update notifies nothing old.
- **Logs** count and name ids only (account id, notification id, the
  action's key), never a summary, a body or an address.
- **`hocus-owl status`** adds one line, in English as the CLI speaks:
  "Notifications: 2 open (GNOME Shell 46.0)", or "Notifications: no
  server".

### 1.10 Tests

**A fake notification server** on the bench's bus, as `tray::` uses a
fake watcher: it owns `org.freedesktop.Notifications`, answers
`GetCapabilities` (the test chooses, with or without `actions`),
`GetServerInformation`, `Notify` (records each call, gives increasing
ids, honours `replaces_id`) and `CloseNotification` (records it, emits
`NotificationClosed` with reason 3). The test plays the user: `click(id)`
(emits `ActivationToken`, then `ActionInvoked` `default`), `action(id,
key)`, `dismiss(id)` (reason 2), `expire(id)` (reason 1), and stops or
starts the server. The daemon's `notify::` tests, on Dovecot through the
Gmail layer, with a fake window client on the link where needed:

| What | Test |
|---|---|
| Which mail | an important mail (direct, in To) arriving notifies once, its summary and body as section 1.3 says; automated (`List-Id`), forge, in Cc, suspect: none; an on-demand or window-only account: none; the first copy's mail and a mail over 24 hours old: none |
| The mark | `mark_important` on an unread inbox conversation notifies (S7); a second message in it replaces it (`replaces_id`) |
| Once | the daemon restarted: nothing notified again; the migration marks every stored message notified |
| The window | `window_state {focused: true, account: A}`: none for A, one for B; focused on A: `CloseNotification` for A's ids only, B's open; then `account: B` while focused: B's closed |
| Elsewhere | read or archived by "the phone": that notification closed |
| Buttons | "Ranger": a journal record, the mail out of the inbox on Dovecot, the undo notification; its "Annuler": back in the inbox; "Dans 3 h": the return three hours on, the label of that day, `Plus tard/<tomorrow>` from a click after 21:00 (the test clock); a message arrived after the notification stays in the inbox |
| Click | a connected window told `show` with the conversation and the token; with none, `OWL_TEST_WINDOW` started with `--conversation` and `XDG_ACTIVATION_TOKEN` |
| Many | five important mails in one pass: one grouped notification, no buttons |
| The server | none, then one appearing: nothing queued, the next mail sent; without `actions`: no actions; SIGTERM: every open one closed |
| Logs | no subject, name or address in the daemon's log over the whole suite |

Each runs 20 times in a row under load before its merge (D-Bus, timing,
several processes). **The maintainer's acceptance**, on his desktop: a
mail from the test account's helper to himself notifies, and goes away
when he opens the window; "Ranger" from a notification, checked in
Gmail's web page; its "Annuler".

### 1.11 The mockup

Its "Complète (v1)" view: S5's notification as the desktop draws it (the
owl on the account's colour; "hocus-owl · maintenant"; "Gérard Lenoir ·
Travail"; the subject; "Dans 3 h" and "Ranger"), its steps for the
click, each button and its undo notification ("Revient à 11:52"), and
four at once grouped;
S32's sheet with "Me prévient"'s line. Its bell (the desktop's, drawn in
the mockup) keeps hocus-owl's entry until he looks.

## 2. The package

hocus-owl installed, rather than run from the repository: one `.deb`
for the maintainer's Debian (forky/sid), built from a release build by a
script of ours. The need, in his words: "un simple dpkg -i va redémarrer
hocus-owl donc ce sera à jour directement". Installing a newer package
leaves every program running the new version, nothing stopped or
started by hand, nothing lost (section 3.4). Flatpak is Sprint 9 (#147).

| Scenario | What this section gives it |
|---|---|
| Daily use (roadmap, Sprint 8) | "hocus-owl" in the launcher, over his existing configuration and stores |
| Every later sprint | `dpkg -i` of a newer package: the new version runs at once (section 3) |

### 2.1 How it is built

`packaging/deb/build.sh`, with `dpkg-deb` and `dpkg-shlibdeps` (dpkg-dev,
installed): it lays the files out (`packaging/install.sh DESTDIR`, the
layout of section 2.2), writes `DEBIAN/control` and the maintainer
scripts, and builds the package from the release programs in
`$CARGO_TARGET_DIR/release`. Hocuspanda's own package is built the same
way (its `packaging/deb/build.sh` and `check.sh`): one habit for both.

cargo-deb (MIT, 3.8.0) would do as well, licence included: it is a
build tool, never linked, outside `cargo deny`. It is not taken: one more
tool to install, its settings in `Cargo.toml`, and the maintainer
scripts are ours anyway (section 2.6). No debhelper either: its user-unit
scripts restart what section 3.4 replaces another way.

`build.sh` makes the release build itself, the five programs alone (so
no test feature, `faults`, `test-clock` or `raw`, is in them), with the
version of section 2.5:

```sh
packaging/deb/build.sh          # prints the package's path
# runs: OWL_VERSION=<2.5> cargo build --release --locked \
#   -p owl-cli -p owl-daemon -p owl-window -p owl-reader -p owl-extract
```

### 2.2 Where the files go

| Path | What |
|---|---|
| `/usr/libexec/hocus-owl/hocus-owl` | the command (`status`, `mcp`, `check`, the window) |
| `/usr/libexec/hocus-owl/hocus-owl-daemon`, `-window`, `-reader`, `-extract` | the four others |
| `/usr/bin/hocus-owl` | a symbolic link to the command: the one name on the `PATH` |
| `/usr/share/applications/hocus-owl.desktop` | the launcher's entry (section 2.3) |
| `/usr/share/icons/hicolor/scalable/apps/hocus-owl.svg`, `…/{16,24,32,48,64,128,256}x…/apps/hocus-owl.png` | the icon |
| `/usr/lib/systemd/user/hocus-owl.service` | the user service (section 3.1) |
| `/etc/xdg/autostart/hocus-owl-daemon.desktop` | starting with the session (section 3.2), a conffile |
| `/usr/share/doc/hocus-owl/copyright` | MIT, machine-readable, with the MPL-2.0 crates the reader carries (decision 0003) |

**From beside**: each program finds the others in its own folder, read
once at its start from `/proc/self/exe` (which resolves the
`/usr/bin/hocus-owl` link to `/usr/libexec/hocus-owl/`). Read at start,
because once dpkg replaced a running program, `/proc/self/exe` names
`…/hocus-owl-window (deleted)`: a path to run again must not come from
it then (section 3.6). The repository's build keeps working as today:
the five side by side in `target/release`.

`hocus-owl`'s line for `claude mcp add` names `/usr/bin/hocus-owl` when
that link leads to the program running, else the program's own path.

**Nothing outside these files**: the package never reads or writes
`$HOME`, the configuration, the stores, the socket or the keyring. Only
`hocus-owl-daemon` writes those (foundations section 2), at the user's
own run.

### 2.3 The desktop file and the icon

```ini
[Desktop Entry]
Type=Application
Name=hocus-owl
Comment=Mail, each account apart
Comment[fr]=Le courrier, chaque compte à part
Exec=hocus-owl
Icon=hocus-owl
Terminal=false
Categories=Network;Email;
Keywords=mail;e-mail;gmail;courriel;
StartupNotify=true
SingleMainWindow=true
```

Its name, `hocus-owl.desktop`, is the window's Wayland app id
(`APP_ID`) and the notifications' `desktop-entry` hint (section 1.3), so
the desktop ties the window, its notifications and its launcher entry
together. `Exec=hocus-owl` shows the open window or starts one (as
today). No `MimeType` (`mailto:` is not handled yet). `Name` stays
"hocus-owl" while the shown name is undecided (roadmap, "What runs
alongside").

**The icon**: the mockup's owl (`ic.owl`, the window header's logo), its
light strokes on a dark rounded tile, so it reads on light and dark
launchers; one SVG, and PNGs drawn from it once by an ignored test (as
`tray::pixmap` writes the tray's), committed under `packaging/icons/`.
The look is the mockup's to show ("Au Sprint 8").

### 2.4 What it depends on

- **Depends**: what `dpkg-shlibdeps` finds in the programs (libc, …),
  plus the libraries the window opens at run time, which it cannot see
  (Wayland's client library, xkbcommon, Vulkan's loader, EGL): the lot
  checks the list by starting the window in a fresh container.
- **Recommends**: `gnome-keyring` (a Secret Service), `gnome-online-accounts`
  (Gmail's sign-in until Sprint 9), `dbus-user-session`,
  `xdg-desktop-portal` (the composer's file chooser).
- **No systemd**: neither `systemd` nor `init-system-helpers` is a
  dependency. The unit file is inert without systemd, and the scripts
  call systemd's tools only when it runs (section 2.6). Section 3.9 says
  what works without it.

### 2.5 The version

One string for every program and the package, set at build time:
`owl_link::VERSION` is `OWL_VERSION` when the build has it, else
Cargo's `0.1.0`. `build.sh` makes it
`<Cargo's version>+<UTC build time>.g<commit>`:
`0.1.0+202611251053.g4c6e782`, and the package's `Version` that string
and `-1`. The build time makes each build a new version, in order, even
two of the same commit, so every `dpkg -i` is an upgrade; Cargo's
version moves when the maintainer says a release (none planned before
Sprint 9).

It is in each program's `--version` (`hocus-owl-daemon
0.1.0+202611251053.g4c6e782`), the link's `welcome` (as today), and
`hocus-owl status`'s first line (section 3.8). The window has no "About"
and gets none. A build from the repository without `OWL_VERSION` says
`0.1.0`, and never takes itself for an upgrade of another (section 3.4).

### 2.6 Install, upgrade, remove, purge

The maintainer scripts touch no user's process and no user's files.

- **postinst** (configure): when systemd runs (`/run/systemd/system`
  exists) and `deb-systemd-invoke` is there, `deb-systemd-invoke --user
  daemon-reload`, so each user's service manager reads the unit as it now
  is (init-system-helpers 1.66 and later loop over every running user
  manager with `systemctl --user --machine UID@`). Nothing is enabled
  (the unit has no `[Install]`, section 3.2), nothing started or
  restarted: the running background process replaces itself (section
  3.4).
- **prerm**: nothing.
- **postrm** (remove, purge): the same `daemon-reload`. Purge removes the
  autostart entry (a conffile, kept on remove as every conffile).
- **Install with no session open**: nothing runs, nothing to do; the
  next login starts the new version (section 3.2).
- **Remove with hocus-owl running**: its background process sees its
  program gone and stops as on SIGTERM (section 3.4); a window open stays
  until closed, its link waiting.
- **Remove and purge leave** the configuration, the stores, the lock,
  the socket's folder and the keyring's items untouched: nothing of
  theirs is the package's.

### 2.7 Checking it

`packaging/deb/check.sh PACKAGE` (run by `build.sh`): the package holds
the files of section 2.2, no more, no fewer, with their modes; each
program answers `--version` with the package's version; `lintian` has
nothing to say but the overrides of `packaging/deb/lintian-overrides`,
each with its reason (no manual pages, for one). The maintainer's
machine has no lintian yet: the script says it skipped it, and the lot
runs it once installed.

**Not in CI** (its minutes are limited): the package is built and
checked on the maintainer's machine, before each install. The CI job
still builds the five programs as today, so a build the package needs
cannot break unseen.

**Done when** (#137): on the maintainer's machine, `dpkg -i` gives
"hocus-owl" in the launcher; it opens the window over his configuration
and stores; `dpkg -r`, then `dpkg -P`, leave the configuration, the
stores and the keyring as they were (`hocus-owl check` and the
keyring's items, before and after).

## 3. Starting with the session, and after an upgrade

The background process runs from the session's start, so the tray's owl
and new mail are there without opening the window; it stops cleanly
with the session; and after an upgrade every program runs the new
version with nothing lost: no gesture, draft, outbox entry or journal
record. The maintainer's decisions (2026-11-25): a **systemd user
service**; an open window **relaunches itself** (its draft saved, the
same account and place, no banner); #137 and #138 are **one lot**.

| Scenario | What this section gives it |
|---|---|
| S5 | After a reboot, the owl in the tray and notifications without opening the window |
| Daily use | `dpkg -i` while a send is held, a gesture waits and the composer is open: all there after, in the new version |

### 3.1 The user service

`/usr/lib/systemd/user/hocus-owl.service`:

```ini
[Unit]
Description=hocus-owl's background process
PartOf=graphical-session.target
After=graphical-session.target

[Service]
Type=exec
ExecStart=/usr/libexec/hocus-owl/hocus-owl-daemon
ExecReload=/bin/kill -HUP $MAINPID
Restart=on-failure
RestartSec=5
# 3: another background process holds the lock: not a failure.
SuccessExitStatus=3
RestartPreventExitStatus=3
```

- **Restarted if it crashes** (`on-failure`, after 5 s); a stop, an
  upgrade's exec or a second one finding the lock taken (now exit status
  3, said "another background process runs, PID n") are not failures.
- **Logs in the user's journal**: `journalctl --user -u hocus-owl` (its
  stderr, as today; still ids only, never content).
- **Stopped with the session**: `PartOf=graphical-session.target`, where
  the desktop has that target (GNOME, KDE); elsewhere when the user's
  service manager stops, at his last session's end. SIGTERM, then
  systemd's 90 s; the stop of section 3.5 fits in them.
- **SIGHUP** reads the configuration again (`systemctl --user reload
  hocus-owl`), as today.
- **Its environment** is the user manager's: the session's bus, and the
  display variables the desktop imports into it (GNOME, KDE and
  Hocuspanda do), which the windows it starts need. It knows it runs as
  the unit by systemd's `INVOCATION_ID`.
- **The windows it starts** (the owl's click, a notification's click)
  are moved into a scope of their own (`StartTransientUnit`,
  `app-hocus\x2dowl-<pid>.scope`, the program held at its start until it
  is moved), so a restart or stop of the service never takes a window
  with it (systemd kills a unit's whole control group).

### 3.2 How the session starts it

One entry starts it, in every desktop: the XDG autostart entry
`/etc/xdg/autostart/hocus-owl-daemon.desktop`.

```ini
[Desktop Entry]
Type=Application
Name=hocus-owl
Comment=Keeps the mail and the owl in the tray
Comment[fr]=Garde le courrier et la chouette dans la barre
Exec=/usr/libexec/hocus-owl/hocus-owl-daemon --session
TryExec=/usr/libexec/hocus-owl/hocus-owl-daemon
Icon=hocus-owl
NoDisplay=true
Terminal=false
```

`hocus-owl-daemon --session`: when the session's bus has a user service
manager (`org.freedesktop.systemd1`) that knows `hocus-owl.service`, it
asks it to start the unit (`StartUnit`, a no-op when it runs) and exits;
otherwise it is the background process itself. The window starts the
background process the same way (its `Daemon::start` runs `--session`),
so under systemd the background process is always the unit's, whoever
started it.

Why one entry, and not the unit enabled for every user
(`WantedBy=graphical-session.target`, with `X-systemd-skip=true` on an
autostart entry for the others):

- **The maintainer's desktop has no `graphical-session.target`.**
  Hocuspanda starts XDG autostart entries itself and reads none of the
  keys other desktops add (its `hocus-xdg` crate, `autostart.rs`), so a
  unit wanted by that target would never start there.
- **The desktop's switch works.** Turning hocus-owl off in the
  desktop's start-up applications (Hocuspanda's Settings list them; a
  copy with `Hidden=true` in `~/.config/autostart` everywhere) turns it
  off, systemd or not. A unit enabled globally would ignore it.
- **No double start.** systemd's `systemd-xdg-autostart-generator`
  (GNOME, KDE) makes the entry a unit that runs `--session`, which asks
  for `hocus-owl.service`: one background process. `X-systemd-skip=true`
  (its man page: "No service will be generated if set to true") is not
  needed, and would leave those desktops nothing to start it.
- **Nothing to enable**: no `deb-systemd-helper`, no `systemctl
  --global enable`, nothing left in `/etc/systemd/user` after a purge.

A desktop that starts no XDG autostart entry (a bare window manager):
nothing starts with the session; the window starts it when opened, as
today, and the user may add `hocus-owl-daemon --session` to his start
file (section 3.9).

### 3.3 Stopping

As today on SIGTERM (foundations section 4), with section 3.5's drain,
bounded at 30 s: a submission already signed in may finish, then
anything in flight is cut (an entry cut after the final dot is
`unknown`, then `checking` finds it in All Mail: never sent twice).
Its notifications are closed (section 1.5). Without a service manager,
the session's bus closing (logging out ends it) stops it the same way,
so no background process outlives its session with a dead bus.

### 3.4 After an upgrade: the background process replaces itself

**What restarts it**: the background process itself. It notices that
its program was replaced, finishes what is in flight, and runs the new
program in its own place (`execve`, the same PID). This works the same
with systemd (the unit's main PID does not change; the service stays
active, its logs in the journal), without it, and for a background
process the window started outside the unit.

The steps:

1. **Noticed**: every 5 s (monotonic), the program's path, read at start,
   is compared with the file it runs (device and inode). dpkg never
   writes a program in place: it unpacks each file beside it
   (`.dpkg-new`) and renames them all into place at the end of the
   package's unpack (its deferred extraction, dpkg's changelog: #578635,
   #635683), so a new program is a new inode.
2. **Settled**: the five programs unchanged for 2 s, the new
   `hocus-owl-daemon --version` answers within 5 s with another version.
   The same version (a reinstall): nothing. No answer (a broken file):
   logged, it goes on serving, and looks again at the next change. No
   program at the path for 10 s (removed): it stops as on SIGTERM.
3. **Drained** (section 3.5): nothing new starts that a stop would cut;
   what is in flight finishes. Reading, gestures and drafts are still
   recorded meanwhile.
4. **Told**: the event `upgrading {version}` to every client; windows
   save and leave (section 3.6). It waits until they left, 10 s at most.
5. **Stopped**, as on SIGTERM, except its notifications stay open
   (handed over, section 3.5).
6. **Replaced**: `execve` of the same path with the same arguments. The
   lock's descriptor is kept open across it (`OWL_HANDOVER_LOCK`), so no
   other process takes the lock between the two; the new program reads
   the handover and goes on as at any start: stores opened, the copy
   resumed, the journal's and the outbox's records taken up.

**Why not the package restarting the service.** debhelper's
`dh_installsystemduser` at compat 14 writes a postinst that runs
`deb-systemd-invoke --user restart` (its autoscript
`postinst-systemd-user-restart`, init-system-helpers ≥ 1.66), which runs
`systemctl --user --machine UID@ restart` in each logged-in user's
manager (systemd ≥ 249). It would do on Debian with systemd, but:
nothing without systemd; nothing for a background process the window
started outside the unit; and it starts the unit in every logged-in
user's manager where it is enabled, users who never opened hocus-owl
included. A `.path` unit watching the program is systemd's only too,
and restarts by stop and start, a window then seeing it gone. The
daemon's own check costs a timer and an `execve`.

**A session closed at install**: nothing to replace; the next login
starts the new program.

### 3.5 Nothing lost

What a stop already keeps (foundations section 4, triage, writing): a
gesture is a journal record before anything is sent; a record waiting is
sent by the next process; a step in progress finishes or is found again
by reading the server; drafts are written by the writer as they are
saved; the copy resumes where it stopped (copy.md: steps committed,
budget and pause kept). What an upgrade adds:

| What | During the drain |
|---|---|
| Gestures | the record being sent finishes its step; no new record starts; the next process sends the rest |
| Outbox | no new SMTP session; one in flight finishes (2 minutes at most, then cut: `unknown`, `checking`); `held` and `queued` entries wait, held again 10 s by the new process (writing.md section 6) |
| Copy, catch-up, rescan, extraction | no new step; the step running ends; resumed by the new process |
| A sign-in attempt held (window-reading.md section 8) | waited for until used or forgotten (its 30 minutes): it lives in memory and with the window's connection |
| Drafts | saved by the window before it leaves (section 3.6); the writer commits them before stopping |
| Notifications, the tray's "new" | handed over: the open notifications' ids (with their account and conversation, no subject) and each account's "new since" written to `$XDG_RUNTIME_DIR/hocus-owl/handover.json` (0600) just before `execve`, read and removed by the new program; ignored when older than a minute or when the notification server's owner changed. Section 1.5's "closed when it stops" is for a stop, not an upgrade |
| The tray | its icon goes for the second of the exec and comes back |

`hocus-owl status` says a drain while it lasts ("Restarting into
0.1.0+…: a send in progress").

### 3.6 The window relaunches itself

On `upgrading`, a window:

1. **Saves its draft**: the close path of #133 (`Window::close()`: the
   composer's draft saved and closed, 5 s at most).
2. **Asks the compositor for an activation token** for itself, when it
   is focused, so the new window takes the focus back.
3. **Runs the new program in its place**: `execve` of the window's path
   read at its start (never `current_exe()` then), with
   `--account ID --place PLACE [--conversation ID] [--draft ID]
   [--size W×H] [--maximized]` and `XDG_ACTIVATION_TOKEN`. `--place` is
   the list shown (`inbox`, `sent`, `all`, `set-apart`, `later`,
   `drafts`, `outbox`); `--draft` reopens the composer on that draft. A
   search typed, the list's scroll and the reader's selection are not
   kept.

No banner, nothing to click. The new window waits for the new background
process as at any start (its link, 5 s, then every 2 s).

- **A sheet open** (an account's settings, adding an account, the
  composer's file chooser): the window stays, and relaunches when the
  sheet closes. It reconnects meanwhile to the new background process,
  as after any restart, while the protocol is the same; another
  protocol refuses it, and it relaunches at once (what the sheet held
  unsaved is lost: protocol bumps are rare, foundations section 5).
- **A window that missed `upgrading`** (it was not connected): when it
  connects, a `welcome` of another version than its own, while its own
  program on disk (`--version`) now answers that version, makes it do
  the same. A version that differs otherwise (a background process of
  another build, section 3.10) changes nothing while the protocol
  agrees.
- **The reader** (`hocus-owl-reader`) is the window's child: the new
  window starts the new one.

### 3.7 The MCP server

`hocus-owl mcp` is started by the user's agent (its host, on stdin and
stdout), never by hocus-owl nor with the session: search-mcp.md's "the
MCP server started with the session" (its section 12) is closed by this:
none is. During an upgrade the one running keeps its old program until
its agent ends it: `upgrading` ends a `wait_for_changes` in progress
with no change; the next call connects again (as today after any
restart); with the same protocol it goes on; with another, each tool
answers the background process's words ("another version of hocus-owl:
restart your agent's session"), and the next session runs the new
program.

### 3.8 On the link, and `hocus-owl status`

Protocol 1, additions only:

| What | Change |
|---|---|
| event `upgrading {version}` | sent once the drain is done, before the windows leave (section 3.4, step 4) |
| `status`' answer | gains `version`, `program` (the background process's path), `service` (`systemd` or none) and `restarting` (the new version, while a drain lasts) |

`hocus-owl status`' first line: "Background process
0.1.0+202611251053.g4c6e782, PID 4242, /usr/libexec/hocus-owl/hocus-owl-daemon,
systemd service", and "Restarting into …" during a drain. In English, as
the CLI speaks.

### 3.9 Without systemd

No dependency on it (section 2.4), and hocus-owl stays usable:

| | With systemd | Without |
|---|---|---|
| Starting with the session | the autostart entry, into the unit | the autostart entry, the program itself (where the desktop runs XDG autostart) |
| Opening the window first | it starts the unit | it starts the program, as today |
| After an upgrade | replaced in place (section 3.4) | the same |
| Stopping | with the session's target, or the user's manager | the session's bus closing, or SIGTERM |
| After a crash | restarted after 5 s | not restarted: the owl goes; the window, opened, starts it again |
| Logs | the user's journal | the stderr of what started it |

That far and no further: no init scripts, no supervisor of our own.
Tested by the bench, which has no systemd: every test but the unit's
runs the path without it.

### 3.10 The first install, from a run by hand

Today the maintainer runs `~/github/hocus-owl-target/release/hocus-owl`;
its background process holds `daemon.lock` and the socket. Installing
the package changes no running process: that one keeps serving (the
packaged window talks to it while the protocol agrees, a version
differing changes nothing, section 3.6), and its program is not
replaced, so it never replaces itself. The unit started at login finds
the lock taken and ends (status 3, not a failure). So, once: reboot, or
stop that process by its PID, after the install. From then on the
session's background process is the package's.

The secretary's MCP line names the program it was added with: once,
`claude mcp add` again with `/usr/bin/hocus-owl` (hocus-owl never writes
Claude Code's files; README.md's line).

### 3.11 Tests

**The bench** copies the programs into the sandbox (`bin/`, the five
side by side), and a test replaces one as dpkg does (a new file renamed
over it); the build's own programs are never replaced. `OWL_TEST_VERSION`
makes a program say that version (an old one); the background process
drops it from the environment at its `execve`, so the program run then
says its own.

| What | Test |
|---|---|
| The old and the new (#138) | the daemon's `upgrade::`: an "old" background process, a fake window subscribed; the program replaced: `upgrading`, then the same PID answers the new version; the journal's and the outbox's rows as before, counted |
| Nothing lost | a held send, a gesture waiting (the proxy frozen) and a draft saved: after, one submission, the gesture sent once, the draft as saved; a submission in flight (`Act::Delay` at the dot): the exec waits for its `250`, one submission; a gesture step held (`proxy.hold`): finished before, never sent twice |
| Not an upgrade | the same version (a reinstall): nothing; a file that does not run: it goes on serving; the program removed: it stops, exit 0 |
| The lock | no second process gets it during the exec (a test starting one in a loop meanwhile: each refused, status 3) |
| Notifications | with the fake server: none closed by the upgrade; a click on one after it acts in the new process |
| `--session` | a fake `org.freedesktop.systemd1` on the bench's bus: `StartUnit hocus-owl.service`, nothing else run; without it: the program runs itself |
| The session's bus | the bench's bus stopped: the background process stops as on SIGTERM |
| The window | the window's `upgrade::` (the fake background process): on `upgrading`, `draft_save` and `draft_close` first, then the relaunch asked with `--account`, `--place`, `--conversation`, `--draft` (a `Desktop` hook stands for `execve`); a sheet open: after it closes; another protocol: at once; a `welcome` of the version its program now answers: relaunched; of another: nothing |
| The MCP server | `owl-mcp`'s `mcp::`: an upgrade during `wait_for_changes`: it returns, and the next call reads the new process |
| The package | `check.sh` on the built package (section 2.7) |

Each runs 20 times in a row under load before its merge (processes, a
kill, time). The unit itself (`systemctl --user`) and `dpkg -i` are never
run by a test: they are the user's session's. **The maintainer's
acceptance**, on his machine: after a reboot, the owl is in the tray
with no window opened; with a send held, a gesture offline and the
composer open, `dpkg -i` of a newer package ends with the new version in
`hocus-owl status`, the window back on the same place with its draft,
the send gone once, the gesture on Gmail; `journalctl --user -u
hocus-owl` holds the background process's lines.

## Choices to confirm (sections 2 and 3)

1. **What restarts the background process after an upgrade**: it
   replaces itself in place (section 3.4: works without systemd, keeps
   the unit's PID); or the package restarts the user service, as
   debhelper does (systemd only). Recommended: itself. The decision's
   "restarted by systemd" becomes "replaced in place, under systemd's
   watch".
2. **How the session starts it**: one autostart entry that asks systemd
   for the unit when it runs (section 3.2); or the unit enabled for every
   user on `graphical-session.target`, with an autostart entry marked
   `X-systemd-skip=true` for the other desktops. Recommended: the one
   entry (Hocuspanda has no such target; the desktop's switch works).
3. **Building the package**: a `dpkg-deb` script, as Hocuspanda's; or
   cargo-deb. Recommended: the script.
4. **Where the programs go**: `/usr/libexec/hocus-owl/`, with only
   `/usr/bin/hocus-owl` on the `PATH`; or all five in `/usr/bin`.
   Recommended: libexec.
5. **The version**: Cargo's version, the build time and the commit
   (`0.1.0+202611251053.g4c6e782`); or Cargo's version, bumped by hand at
   each package. Recommended: the build time (every `dpkg -i` is an
   upgrade).
6. **Turning off the start with the session**: the desktop's start-up
   applications only; or also a switch in hocus-owl. Recommended: the
   desktop's (the account's "Me prévient" already quiets each account).
7. **The first install, with the run by hand still going**: reboot, or
   stop it by its PID, once; or the packaged one asking it to hand over.
   Recommended: once by hand.
8. **The package in CI**: built and checked on the maintainer's machine
   only; or a CI job on each sprint's pull request. Recommended: his
   machine.
9. **The launcher's icon**: the window header's owl, light strokes on a
   dark rounded tile, in the mockup. Recommended: yes.

## Choices, confirmed

The maintainer's choices of 2026-11-24, for section 1.

1. One notification per conversation, replaced by its newer mail; more than three at once in one account make one grouped notification, without buttons.
2. A notification shows the sender's name and the subject; a mail set apart, its sender only; never the text.
3. "Plus tard" from a notification is **in 3 hours**, its button "Dans 3 h"; its undo notification says when it comes back ("Revient à 11:52", "Revient demain 0:30" past midnight); the label is the day of that time.
4. Looking at the window closes **only the account shown**'s notifications; the others' stay until that account is shown (switching account in a focused window closes that account's).
5. A window focused on the account means no notification; behind, minimised or on another account, one goes out.
6. "Me prévient" covers the dot and the notifications: no separate switch.
7. A mail over 24 hours old never notifies (after a long time off, the dot says it).
8. A Plus tard return notifies only when its conversation is important.
