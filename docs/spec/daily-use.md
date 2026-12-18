# Sprint 8: daily use

Status: **draft, in part**. Section 1, **Notifications** (#139): its
choices are the maintainer's (2026-11-24, "Choices, confirmed" at the
end). Sections 2, **The package** (#137), and 3, **Starting with the
session, and after an upgrade** (#138), one lot: approved, their
choices the maintainer's (2026-11-25, "Choices, confirmed (sections 2
and 3)"). Sections 1 to 3 are coded. Sections 4 to 13 (#136, 2026-11-25),
approved with the mockup's "Au Sprint 8" view; his choices of 2026-11-25
are in "Choices, confirmed (sections 4 to 12)", and the owl is kept as
it is (section 8, 2026-11-26): a
sign-in that expires (4, S4, #141), a send stuck while the window is
closed (5, #142), `mailto:` links and the desktop's handler (6, #143),
the owl's dot saying what is new (7, #132), the owl kept as it is (8,
#82), tooltips (9, #130), Tab in the composer (10, #131), pruning (11,
#144), the test account and the acceptance (12, #145), the mockup (13).
Quiet hours and focus (S11) were dropped on 2026-11-25. Tickets:
[sprint-8-tickets.md](sprint-8-tickets.md).

The reference for the visible sections is the mockup
([mockups/index.html](../../mockups/index.html)): its "Au Sprint 8"
view (section 13), and "Complète (v1)" for section 1. Built on
[window-reading](window-reading.md) (the tray, an account's three modes,
its states and sign-in, the window's link), [triage](triage.md)
(gestures, the journal, undo, Plus tard, important), [writing](writing.md)
(the composer, the outbox) and [copy](copy.md) (signing in, keeping up),
which it extends and does not redesign. Needs §2 (B1), §4 (S3–S9, S20,
S34), §5 ("Notifications"), §6.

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
| S11 | Dropped (2026-11-25): the desktop's do-not-disturb holds them back |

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
5. **Nothing holds it back.** Quiet hours and focus are the desktop's
   do-not-disturb (S11 dropped, 2026-11-25): the server keeps the
   notification in its bell without a bubble.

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
- **"Ranger"** (`archive`): the window's "Ranger" (triage.md, confirmed
  choice 9: it reads and archives).
- Both are **the user's own gestures**, as if made in the window: one
  journal record each, written by the background process's writer
  before anything is sent, sent by the sender, waiting offline as any
  gesture (triage.md sections 2–4). They act on the messages the
  notification showed, never "the conversation now": a message arrived
  since stays in the inbox (as a fold's "Ranger", triage.md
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
started by hand, nothing lost (section 3.4). A Flatpak is someday, maybe (#147, [opening](opening.md) section 9.2).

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
| `/etc/apparmor.d/hocus-owl` | the reader's and the extractor's AppArmor profiles (section 2.8), a conffile |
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
Exec=hocus-owl %u
Icon=hocus-owl
Terminal=false
Categories=Network;Email;
Keywords=mail;e-mail;gmail;courriel;
MimeType=x-scheme-handler/mailto;
StartupNotify=true
SingleMainWindow=true
```

Its name, `hocus-owl.desktop`, is the window's Wayland app id
(`APP_ID`) and the notifications' `desktop-entry` hint (section 1.3), so
the desktop ties the window, its notifications and its launcher entry
together. `Exec=hocus-owl` shows the open window or starts one (as
today). No `MimeType` (`mailto:` is not handled yet). **Amended by
section 6.3** (the maintainer's choice of 2026-11-25):
`Exec=hocus-owl %u` and `MimeType=x-scheme-handler/mailto;`, so the
desktop offers hocus-owl for `mailto:` links and he chooses it there. `Name` stays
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
  3.4). Where AppArmor runs (`/sys/kernel/security/apparmor` and
  `apparmor_parser`), `apparmor_parser --replace` loads the workers'
  profiles (section 2.8); a parser that refuses them says so on stderr
  and the install goes on.
- **prerm**: nothing.
- **postrm** (remove, purge): the same `daemon-reload`; on remove,
  `apparmor_parser --remove` takes the workers' profiles out of the
  kernel. Purge removes the autostart entry and the profiles' file
  (conffiles, kept on remove as every conffile).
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
the AppArmor profiles name the two workers' paths and `apparmor_parser
-Q` reads them (parse only, nothing loaded; skipped, and said, without
the tool),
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

### 2.8 The workers' namespaces on Ubuntu (#251)

The reader and the extractor confine themselves in user, network and
mount namespaces of their own, Landlock where the system refuses them
(decision 0003, "The workers' confinement"). Ubuntu 24.04 refuses them
to an unconfined program: `kernel.apparmor_restrict_unprivileged_userns`
is 1 by default, and its default AppArmor profile "allows the use of
user namespaces for unprivileged and unconfined applications but will
deny the subsequent use of any capabilities within the user namespace"
([Ubuntu 24.04 release notes][noble], [the 23.10 spec][spec],
[Launchpad #2046477][lp]). The namespace is made, but mounting the
empty root fails, and the worker falls back to Landlock.

A program gets its namespaces back from a profile that names its path
with the `userns` rule, unconfined otherwise (ABI 4.0, AppArmor 4.0 and
later), as Ubuntu's own profiles for browsers do ([the spec][spec];
[Chromium's note][chromium]). `packaging/apparmor/hocus-owl` holds two,
`hocus-owl-reader` and `hocus-owl-extract`, attached to
`/usr/libexec/hocus-owl/hocus-owl-reader` and `…-extract`: they grant
that one right and confine nothing more. Ubuntu 22.04 (AppArmor 3)
neither restricts namespaces nor reads the `userns` rule: the postinst
says the parser refused the file, and the workers make their namespaces
anyway. Debian (forky) restricts nothing; the profiles load and change
nothing there.

**CI's runner** (`ubuntu-24.04`, `ci.yml`): run 50401161081 passed every
confinement test, but its log does not say which layer the workers got.
GitHub's image keeps Ubuntu's setting, as far as is known (a pull
request to lift it in the image was closed, [runner-images #10443][gh]),
so the workers should be on Landlock there. The tests now print each
worker's layer and why the machine refuses namespaces, and CI's profile
shows that output (`.config/nextest.toml`): the next run says it. In
CI, a worker on Landlock where nothing refuses namespaces fails, and a
worker with no layer fails everywhere.

[noble]: https://documentation.ubuntu.com/release-notes/24.04/
[spec]: https://discourse.ubuntu.com/t/spec-unprivileged-user-namespace-restrictions-via-apparmor-in-ubuntu-23-10/37626
[lp]: https://bugs.launchpad.net/bugs/2046477
[chromium]: https://chromium.googlesource.com/chromium/src/+/main/docs/security/apparmor-userns-restrictions.md
[gh]: https://github.com/actions/runner-images/issues/10443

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
  A long task of the process (the socket's server, the rescan, the
  pruning, the drafts' uploads, the notifier, the tray, the repair, the
  attachments' text) that panics, or ends without being asked to, stops
  it as SIGTERM would, the log naming the task, then exits with a
  failure, so that it is restarted (#248); the tray and the repair may
  end by themselves when the session's bus refuses or lacks them. A
  panic's log says where (file and line), never its message, which may
  quote a mail. An account's sync is not one of them: its panic is the
  account's alone (copy.md section 7, #287).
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
| Outbox | no new SMTP session; one in flight finishes (2 minutes at most, then cut: `unknown`, `checking`); `held` and `queued` entries wait, held again 10 s by the new process (writing.md section 6); a sent message being looked for in All Mail is cut (it only reads), looked for again by the new process |
| Copy, catch-up, rescan, extraction | no new step; the step running ends; resumed by the new process |
| A sign-in attempt held (window-reading.md section 8) | waited for until used or forgotten (its 30 minutes): it lives in memory and with the window's connection |
| Drafts | saved by the window before it leaves (section 3.6); the writer commits them before stopping |
| Notifications, the tray's "new" | handed over: the open notifications' ids (with their account and conversation, no subject) and each account's "new since" (**amended by section 7.2**: the store keeps it, `meta.looked_at`; not handed over) written to `$XDG_RUNTIME_DIR/hocus-owl/handover.json` (0600) just before `execve`, read and removed by the new program; ignored when older than a minute or when the notification server's owner changed. Section 1.5's "closed when it stops" is for a stop, not an upgrade |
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
   `drafts`, `outbox`, `trash`, `spam`); `--draft` reopens the composer on that draft. A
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
| Nothing lost | a held send, a gesture waiting (the proxy frozen) and a draft saved: after, one submission, the gesture sent once, the draft as saved; a submission in flight (`Act::Hold` at the dot, released once the drain began): the exec waits for its `250`, one submission; a send accepted and looked for in All Mail over the frozen link: the drain cuts the lookup (it only reads), the new process finds it sent; a gesture step held (`proxy.hold`): finished before, never sent twice |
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

## 4. A sign-in that expires (S4)

Google refuses a token, GNOME's account asks for attention, an app
password was revoked: the account stops its network work (copy.md
section 5, SYNC-70) and the window says it in words (window-reading.md
section 10). What Sprint 5 left for this sprint: being told **with the
window closed**, getting back in without hunting for the right screen,
and the account coming back by itself when GNOME's account is fixed.
Nothing the user did meanwhile is lost (#141).

| Scenario | What this section gives it |
|---|---|
| S4 | A notification names the account in plain words and offers "Se reconnecter"; the owl says it too; what waits leaves once signed in |

### 4.1 When it is told

One notification when an account **enters** *needs sign-in* (copy.md
section 5's reasons: `goa_attention`, `goa_missing`, `goa_mail_off`,
`password_refused`, `app_password_required`; and the submission server
refusing the sign-in twice, writing.md section 6), and:

- the account is "Me prévient", **or** something of the user's waits on
  it: a gesture recorded and not sent, a send `held` or `queued`. An
  account "Dans la fenêtre seulement" or "À la demande" with nothing
  waiting says it in the window only (S3: it never interrupts);
- no window is focused on that account (its banner says it there:
  section 1.1, rule 4's reason).

**Once per episode**, from entering *needs sign-in* to being signed in
again. A restart of the background process that finds the account still
refused tells it once more (a reminder per session, as at each login);
an upgrade does not (the episode and the id are handed over, section
3.5). `unavailable`
(no GNOME accounts here) is a set-up, not an expiry: the window only.

### 4.2 What it shows

| Field | Value |
|---|---|
| `summary` | "<Perso> : à reconnecter" |
| `body` | the reason in the catalogue's words, naming no address: "Google demande de te reconnecter, dans les comptes en ligne de GNOME." · "Le compte n'est plus dans les comptes en ligne de GNOME." · "Le courrier est coupé pour ce compte dans les comptes en ligne de GNOME." · "Gmail a refusé son mot de passe d'application." · "Gmail demande un mot de passe d'application."; then, when something waits, "1 message et 2 gestes attendent." ("Gmail" only for a Gmail account, else "le serveur") |
| `actions` | `default` and `reconnect` "Se reconnecter": both open the window on that account with its reconnecting sheet (window-reading.md section 8, step 1 for that account) |
| icon, hints | section 1.3's: the owl on the account's colour; `category` `network.error`; `urgency` 1; `transient` false; `desktop-entry` |

**Closed** when the account signs in again, when he looks at that
account (section 1.5: its banner then says it), when the account is
removed or turned "À la demande" with nothing waiting, and when the
background process stops.

### 4.3 The owl

The tooltip's line for that account says "<Perso> : à reconnecter". The
dot turns **amber** (the window's warning colour) while an account that
would notify (section 4.1) needs signing in and no new important mail
makes it red (section 7). Red wins: another account's important new
mail is the more urgent.

### 4.4 Back by itself

- **GNOME's accounts**: the background process follows the account's
  object on GNOME's bus (`PropertiesChanged` on `org.gnome.OnlineAccounts.Account`:
  `AttentionNeeded`, `MailDisabled`; `InterfacesAdded` for an account
  added with that address, the dots rule). When the reason clears, it
  signs in **once**, as `reconnect` does. Accepted: the account goes on
  where it was (the copy, IDLE, the sender), the notification closes,
  and nothing else is said (the window's banner turns into Sprint 5's
  "<nom> est reconnecté" when open). Refused again: *needs sign-in*
  again, without a new notification in this episode. Never a loop
  (SYNC-70): one try per change GNOME announces.
- **An app password** comes back only through the window's sheet ("Coller
  le nouveau"): nothing to follow.
- **"Se reconnecter"** in the window (Sprint 5) is unchanged; the
  notification only opens it.

### 4.5 Nothing lost meanwhile

What Sprints 6 and 7 already do, now tested end to end on an expiry:

- **Gestures** are recorded, shown at once (foundations' rule 9) and
  wait (`Reauth`: triage.md section 3), the user's and the agents'.
- **Sends**: held 10 s, then `queued`; the bar says "En attente d'envoi :
  <Perso> doit être reconnecté" (writing.md section 6). A sign-in refused
  at submission leaves the entry `queued`, never `unknown`.
- **Drafts** are here (Sprint 7's MVP): nothing to wait for.
- **The copy** stays readable and searchable; agents read it as before.
- Signed in again, the sender sends the records in their order, then
  each `queued` entry once; the copy resumes where it stopped.

### 4.6 On the link, and the window

| Request or event | What it does |
|---|---|
| `show {account, sheet?, …}` | gains `sheet: "reconnect"`: the window shows that account with its reconnecting sheet |
| `status`' `sync` | unchanged: `needs_sign_in` and its `reason` (window-reading.md section 14) |

The window takes `--sheet reconnect` beside `--account ID`, for a click
with no window open.

### 4.7 Tests

The daemon's `signin::`, on the bench (`FakeGoa`, the Gmail layer, the
SMTP responder through `Smtp::gmail`, section 1.10's fake notification
server):

| What | Test |
|---|---|
| Told once | `set_attention_needed(true)` on a "Me prévient" account: one notification, summary and body as section 4.2 (no address in either); a second refusal in the episode: none; the daemon restarted while refused: one again |
| Which accounts | "Dans la fenêtre seulement" with nothing waiting: none; the same with a gesture waiting: one, "1 geste attend."; a window focused on the account: none, and focusing it later closes an open one |
| Each reason | `revoke` (the token refused twice), `set_mail_disabled`, `remove`, an app password the bench's Dovecot refuses: each its words |
| Nothing lost | made while refused: a gesture (archive) and a send; the proxy's `commands()` hold neither, the responder's `messages()` none; `sign_in_again`: the account resumes **by itself** (no `reconnect`), the gesture on Dovecot, one submission, the notification closed |
| Refused again | `sign_in_again` then the token still refused: one try, *needs sign-in*, no new notification |
| The owl | the fake watcher: amber with the account refused, red over it when important mail arrives in another account |
| Click | a connected window told `show {sheet: "reconnect"}`; with none, `OWL_TEST_WINDOW` started with `--account` and `--sheet reconnect` |
| Logs | no address and no token in the daemon's log |

The window's `signin::`: `show` with the sheet opens it on that
account. Each runs 20 times in a row under load. **The maintainer's
acceptance**: on the test account, its access removed in GNOME's
Settings then given back, with a gesture and a send made meanwhile
(section 12).

## 5. A send stuck or refused while the window is closed

Sprint 7 says a send that did not leave in the window's bar and in
Boîte d'envoi, so only when the window is open. A send is the user's own
act: when it needs him, he is told wherever he is (#142).

| Scenario | What this section gives it |
|---|---|
| S20 | A send refused, or not found in Envoyés after a cut, is told by a notification that opens its entry |

### 5.1 Which sends

An outbox entry (writing.md section 6) that **reaches** a state asking
the user:

- `rejected`: a permanent refusal (5xx), 24 hours of `deferred`, or the
  SMTP guard's refusal (a bug of hocus-owl: still a message not sent);
- `not_found`: cut after the final dot, then not found in All Mail after
  its 5 minutes of `checking` (SYNC-20);
- later, on a plain server (with Sprint 10's sending there): `unknown`,
  asked at once.

Not told: `held`, `submitting`, `accepted`; `queued` and `deferred`,
which leave by themselves (when they wait for a sign-in, section 4
says it); `unknown` and `checking` on Gmail, which settle in minutes.

**Every account**, whatever its mode: a send is never "on demand".
**None while a window is focused on that account** (its bar says it).
**Once per state reached**: the store keeps when an entry was told
(`outbox.told_at`, cleared when the entry moves; migration 0011, only
adds), so a restart never tells it twice, and an entry sent again (Renvoyer) and not found again
is told again.

### 5.2 What it shows

| Field | Value |
|---|---|
| `summary` | "Pas parti : ton message à <Gérard Lenoir>" (the first To's display name, else its address's domain; "et 2 autres" when more); " · <compte>" when two or more accounts send |
| `body` | the subject, cut at 120 characters, escaped; then "Gmail l'a refusé." (`rejected`) or "Pas trouvé dans Envoyés : sans doute pas parti." (`not_found`). The server's own words stay in the window: they may hold an address |
| `actions` | `default` only: no button. Renvoyer, Garder en brouillon and Rouvrir en brouillon are chosen in the window, where the bar says why |
| icon, hints | the owl on the account's colour; `category` `email`; `urgency` 1; `transient` false; `desktop-entry` |

**A click** opens the window on that account's Boîte d'envoi, the
entry's bar on top (writing.md section 6, "In the window"). **Closed**
when the entry moves on (Renvoyer, Garder en brouillon, Rouvrir en
brouillon, found after all), when he looks at that account (section
1.5), when the account is removed, when the background process stops.

### 5.3 On the link, and the window

| Request or event | What it does |
|---|---|
| `show {account, place?, outbox?, …}` | gains `place` (section 3.6's names) and `outbox` (an entry's id): the window shows that place, the entry's bar first |

The window takes `--outbox ID` beside `--place outbox`.

### 5.4 Tests

The daemon's `outbox::`, no window connected, the fake notification
server:

| What | Test |
|---|---|
| Refused | `smtp.script(Step::Rcpt, Act::Answer("550 5.1.1 …"))`: `rejected`, one notification, its summary and body, no address, no "5.1.1" |
| Not found | `Act::Cut` at `Step::Dot` (the message not kept), `check_for` shrunk: `unknown`, `checking`, `not_found`, then one notification; with `Act::CutKept`: found, none |
| Not told | offline (`queued`), `deferred` (451): none |
| The window | focused on the account: none; focused on another: one; focusing the account closes it |
| Once | the daemon restarted with the entry `rejected`: none; Renvoyer, not found again: one more |
| Moved on | `outbox {resend}` or `{keep_draft}`: the notification closed |
| Click | a connected window told `show {place: "outbox", outbox}`; with none, `OWL_TEST_WINDOW` started with `--place outbox --outbox ID` |

The window's `writing::`: `show` with an entry selects its bar. Each
runs 20 times in a row under load.

## 6. `mailto:` links, and the desktop's mail handler

Two ways to start a mail from a `mailto:` address, deferred from Sprint
7 by its MVP cut: a link in a mail, and a link anywhere on the desktop
(a web page, a document) once he chose hocus-owl as the desktop's mail
application, in the desktop's own settings (#143, CONT-14; the
maintainer's choice of 2026-11-25: by the desktop only).

| Scenario | What this section gives it |
|---|---|
| S34 | "Nouveau message" from a `mailto:` link, in the reader or from the desktop |

### 6.1 What a `mailto:` fills

Read by `owl-compose` (writing.md section 2, `draft_open`'s `mailto`),
for both ways, so the rule lives in one place:

- **To**: the addresses before `?`, then any `to=`; **Cc**: `cc=`;
  **Objet**: `subject=` (one line: line breaks removed); **the text**:
  `body=` (its `%0D%0A` new lines kept). Percent-decoded as UTF-8; a link
  that does not decode is refused whole ("Ce lien mailto: est mal formé",
  in the reader's status line, or the window's banner for the desktop's).
- **Never**: `bcc`, `attach`, `attachment`, `from`, `in-reply-to`,
  `references`, nor any other header (CONT-14). It never sends.
- **Limits**: the composer's own (100 recipients; an address that does
  not parse stays a red chip, "adresse incomplète", and holds Envoyer);
  the subject cut at 250 characters, the text at 64 KiB.
- **What was left out is said**, by kind, never by value, on one line
  above the text: "Pas repris de ce lien : une pièce jointe, une copie
  cachée" (`attach`/`attachment`, `bcc`; "un expéditeur" for `from`,
  "d'autres en-têtes" for the rest). A fact about the link, so he knows
  it asked for a file; it goes with the first keystroke.

The draft is a **new message** (`mode: new`), saved like any (writing.md
section 2); Fermer keeps it in Brouillons.

### 6.2 In the reader

`mailto:` becomes clickable beside `http(s)` (window-reading.md section
6, which kept it for Sprint 7). Hover or focus shows "Écrire à
<adresse>" in the status line. A click, or Enter on the focused link,
opens the composer as Nouveau message does, **from the account the mail
is in**. A deceptive one (its text an address, its target another:
section 6's second check) opens "Ce lien ne va pas où il le dit" first,
as an `http` link does.

### 6.3 From the desktop

- **The desktop file** (section 2.3) declares
  `MimeType=x-scheme-handler/mailto;` and runs `Exec=hocus-owl %u`, so
  the desktop offers hocus-owl among its mail applications and hands it
  the link.
- **Choosing it is the desktop's**: the user picks hocus-owl in his
  desktop's default applications (GNOME's Settings, KDE's, Hocuspanda's).
  hocus-owl never writes `mimeapps.list` nor any file outside its own;
  the window has no setting for it. A desktop with no mail application
  chosen may already pick hocus-owl, as it would any application that
  declares the type: that is the desktop's rule, and the link only opens
  a composer, which sends nothing by itself.
- **`hocus-owl mailto:…`**: a running window is told (`show_window
  {mailto}`, then `show {mailto}`), else the window starts with
  `--mailto URI`. The composer opens as a new message from the window's
  current account, else the first account of the sidebar that can send
  (a Gmail account, MVP; never a kept copy).
- **Its De line is a choice** while nothing is typed, for this composer
  only (a link from the desktop does not know the account): "De :
  Travail ▾" lists the accounts that can send; another one discards
  the untouched draft (never on a server: drafts are here) and opens the
  same fields from that account. Once typed, De is fixed as for every
  draft (CONT-01).

### 6.4 Tests

| What | Test |
|---|---|
| Reading a link | `owl-compose`'s `mailto::`: writing.md section 14's CONT-14 vector; `to` before `?` and `to=` merged; `%0D%0A` in the text; a subject's line break dropped; invalid UTF-8 refused; 101 recipients; each left-out kind named on the line |
| The reader | the window's `mailto::`: a click on a `mailto:` link asks `draft_open {mode: new, mailto}` on the mail's account; a deceptive one opens the sheet first; hover says "Écrire à …" |
| From the desktop | the window started with `--mailto`, and `show {mailto}` to a running one: the composer from the current account, De a choice until a key is typed; another account discards the untouched draft and opens it there |
| The CLI | `hocus-owl mailto:…` with a window connected: `show_window {mailto}`; with none, the window started with `--mailto` |
| The package | `check.sh`: the desktop file holds `MimeType=x-scheme-handler/mailto;` and `Exec=hocus-owl %u`; `desktop-file-validate` passes |

**The maintainer's acceptance**: a `mailto:` link in a mail; then
hocus-owl chosen in his desktop's default applications, and `xdg-open
'mailto:…'` from a web page opens the composer.

## 7. The owl's dot: what is new since you last looked

The maintainer's change of 2026-11-24 (#132), which amends
window-reading.md section 11: mail left unread kept the dot on, so real
new mail could not be seen arriving. The dot now says **what came since
he last looked**; unread stays the window's (bold rows, counts).

| Scenario | What this section gives it |
|---|---|
| S5, S6, S7 | The dot lights when mail comes, red for an important one, and goes out once he looks, read or not |

### 7.1 What is new

A message is **new** while all of these hold:

1. it **entered the inbox** of a "Me prévient" account **after he last
   looked**: stored by keeping up (copy.md section 7, never the first
   copy), or brought back by Plus tard (triage.md section 8). Gmail's own
   snooze, the phone moving a mail back, a conversation leaving and
   coming back: not new (as section 1.1, rule 2);
2. it is still **unread and in the inbox**: read or archived elsewhere
   (the phone, an agent, the web page), it no longer counts;
3. a fold's mail counts (blue): it is mail that came.

**The dot**, over every "Me prévient" account: **red** when one new
message is important (triage.md section 9; a suspect mail never is),
**amber** when an account section 4.1 would tell needs signing in
(section 4.3), **blue** when
something is new, **none** otherwise. `Status` `NeedsAttention` when
red, as today.

### 7.2 Looking

**He looked** when a window is shown and focused (`window_state
{focused: true}`, section 1.8), on any account: every account's new
mail stops being new (section 1.6), read or not. A notification's click
and the owl's click count (they show the window); closing the window, or
dismissing a notification, do not.

Kept across restarts, so a reboot does not hide what came: each store's
`meta.looked_at` (UTC), held by the background process at once when he
looks and written by each writer once a minute at most, the last one
always before it stops; and `messages.arrived_at` (UTC), written when keeping
up stores a message in the inbox or Plus tard brings it back (migration
0012, only adds; existing rows NULL: nothing old is new). This replaces
section 3.5's handover of "each account's new since": the store keeps
it.

### 7.3 Its tooltip

`hocus-owl`, then one line per "Me prévient" account: "Travail : 3
nouveaux, dont 1 important", "Travail : 1 nouveau", "Perso : rien de
nouveau", "Perso : à reconnecter". The owl's click (#133) is unchanged;
with no window it opens the account with new important mail, else new
mail, else the first.

### 7.4 Tests

The daemon's `tray::`, the fake watcher, on Dovecot through the Gmail
layer:

| What | Test |
|---|---|
| New | a mail arriving: blue, "1 nouveau"; an important one: red, `NeedsAttention`; the first copy's mail: none |
| Looked | `window_state {focused: true}`: none, though both stay unread; the window closed: nothing changes; a new mail then: blue again |
| Elsewhere | the phone marks it read, or archives it: gone from the count |
| Plus tard | a return: blue (red when important) |
| Restart | the daemon restarted: the same dot; `looked_at` kept |
| Words | each tooltip line, French and English |

## 8. The owl, at small sizes (#82): kept as it is

The maintainer's call (2026-11-26): today's owl (#66) stays, with its
dot, in the tray, the window's header, the notifications and the
launcher. Six rounds of new marks were drawn and judged (the variants
and their critiques are on the branch `spec/daily-use-2` after commit
a91248b); none convinced him. #82 leaves Sprint 8, open for later; the
dot's meaning (section 7) is drawn on today's owl, as now.

## 9. Tooltips

Icon buttons say nothing before they are pressed (#130, reported on the
release build of sprint/7).

- **Every control that shows no words** gets a tip with its words from
  the catalogue and, when it has one, its key, drawn as the kit's key
  hint: "Transférer `f`", "Ranger `e`", "Plus tard `b`",
  "Lu `⇧I`", "Non lu `⇧U`", "Remettre dans la
  boîte", "Revenir à la liste `u`", "Ajouter un compte", "Retirer Claire
  Dumas" (a chip's ✕), "Retirer devis-v3.pdf" (a file's ✕), "Effacer la
  recherche `Échap`", "Fermer `Échap`" (a sheet's ✕), "Cocher `x`".
- **A control with words** whose key it does not draw gets a tip with
  its key only; one that draws its key gets none.
- **A control that is off** says why (Envoyer's, writing.md section 2,
  already does).
- **The look**: `ui::tip`'s (the toast's colours, 12 px, over the
  control), on hover, as iced's tooltip shows it. Screen readers already
  get the words (section 13's names); the key joins the node's
  description ("raccourci : f").
- **Built into the kit**: the constructors of icon-only controls
  (`ui::tool`, `ToolButton::bare`, a chip's and a file's ✕) take the
  words as an argument, so none can be built without them.

**Tests**: the window's `accessible::`: every button node of the main
views, the composer and the sheets has a name, and a description with
its key where it has one; `shots::tips`, a few tips shown, both themes.

## 10. Tab in the composer

Tab does not move from the recipients to the subject to the text
(#131).

- **Tab** goes À → Cc → Cci (when shown) → Objet → the text → each
  file's ✕ → Joindre → Supprimer → Fermer → Envoyer; **Shift+Tab** back.
  "Cc Cci" (while hidden) comes after À.
- **In the text, Tab leaves it**, as in Gmail: mail is plain text, a tab
  character is never wanted there. Shift+Tab goes back to Objet.
- **A recipient being typed** becomes a chip on Tab (as on leaving the
  field), then the focus moves.
- **On opening**: a new message's focus is in À; a reply's, a forward's
  and a reopened draft's in the text (as today).

**Tests**: the window's `composer::`: "claire@example.com" typed, Tab: a
chip, the focus in Objet; Tab: the text; Shift+Tab: Objet; with Cc and
Cci shown: À, Cc, Cci, Objet; Tab in the text inserts nothing.

## 11. Pruning

The store keeps what the server said, forever (foundations section 3,
rule 7). What it keeps of **what was asked** need not grow forever:
records long ended, the change feed, drafts sent or deleted, the bytes
of sends long gone (#144). Pruning never removes a message.

### 11.1 What goes, and what stays

Each "ended" counts from the row's own time (a record's `at`, a
draft's `saved_at`, an entry's `sent_at`, else `held_at`).

| What | Goes | Stays, always |
|---|---|---|
| Journal records, with their targets' rows | ended (`done`, `cancelled`, `undone`, or `refused` and left by Laisser) **30 days** ago | anything not ended (`recorded`, `waiting`, `sending`, `checking`, a refusal still shown with Réessayer and Laisser); a record a Plus tard still to come names (`later.record`); a record a draft's version names; the user's `trash` that is a kept message's last gesture (its erase reads it, triage.md section 12); an undo and the record it undoes go together |
| The change feed (`changes`) | entries **30 days** old | anything after the lowest seq the background process itself still follows (the Plus tard clock, notifications, the rescan) |
| Drafts, with their versions' and files' rows | `sent` or `discarded` **30 days** ago | `open`, `closed`, `conflict`, `gone_elsewhere`, `sending` |
| A live draft's versions | `replaced` or `trashed` 30 days ago (drafts on a server, Sprint 10; the rule is written now) | its newest version and its base |
| Outbox entries' **bytes** | `sent` or `cancelled` **7 days** ago | the entry's row (Message-ID, envelope, states: what the reader's "Cci : …" and diagnosis read); every entry not ended (`held` to `not_found`, `rejected`) whole |
| The fetch log (`fetches`) | rows 48 hours old whose blob a message names (the budget counts 24 hours) | a row whose blob no message names yet (adopted at start, foundations section 3) |
| Spam's headers | nothing (confirmed choice 9) | every message |

As built (#144): a draft an outbox entry names keeps its own row (the
entry reads its conversation through it), its versions' and files' rows
going; a draft a message names (its copy brought back) stays whole; the
newest row of the journal, the drafts and the feed stays, and a record
naming an erased message's id above every message's, so no id is given
twice; every record of a message the user trashed here, from that trash
on, stays (its erase reads the message's last gesture).

Then **a blob file goes** once no row names it (messages, drafts, the
outbox, the fetch log): removed after the step's commit; a crash between
the two leaves a file the start's sweep removes (foundations section 3,
rule 5).

**What it means for the user**: `z` reaches back 30 days (triage.md's
confirmed choice 3, "at any time", becomes "within 30 days"); a draft
deleted can be brought back by `z` for 30 days; an MCP agent's cursor
older than 30 days gets search-mcp.md's "Old cursor" words.

### 11.2 How

- **On each store's writer**, in steps of at most 500 rows, one
  transaction each, other writer jobs between two steps, so a gesture
  never waits behind it; never while that account's first copy runs.
- **When**: 10 minutes after the background process starts, then every
  24 hours (monotonic).
- **The feed's floor**: `meta.feed_floor`, the highest seq pruned; a
  reader asking from below it gets `old_cursor` (the MCP's existing
  words), never a silent gap. `changes` gains `at` (UTC; existing rows
  the migration's time).
- **The outbox's bytes**: `outbox` rebuilt so `blob` may be NULL, every
  row and id kept (as 0007 and 0009 rebuilt `journal`).
- **No VACUUM**: the file keeps its size and reuses its free pages;
  rewriting gigabytes would hold the writer for minutes.
- **Logs**: what each pass removed, counted by table, and the bytes
  freed; ids only. `hocus-owl status` adds "Pruned 2 h ago: 1,204
  records, 3 drafts, 41 MB" per account.
- **Migration 0013** (the lot's own, after 0011 and 0012): `changes.at`,
  `meta.feed_floor`, `outbox` rebuilt.

### 11.3 Tests

owl-store's `prune::`, the clock the test's:

| What | Test |
|---|---|
| Records | a journal of every state and age: only the ended ones over 30 days gone, with their targets; a waiting one, a Plus tard to come, a draft version's record, the last `trash` of a kept message, an undo pair split by the 30 days: kept |
| Feed | entries over 30 days gone, the floor set; `changes_since` below it refused; the daemon's `reading::` `changes` with such a cursor: `old_cursor` |
| Drafts and outbox | sent and discarded drafts over 30 days gone with their rows and blobs; a blob a message also names kept; an entry's bytes gone after 7 days, its row kept; a `rejected` one whole |
| Fetch log | rows over 48 hours with a message gone; an unnamed blob's row kept |
| Safety | no message row ever removed (counted before and after); `hocus-owl check` passes after |
| A kill | `faults`' new `Step::Prune`: a kill between a step's commit and its blobs' removal: the next start's sweep removes them, nothing named is lost |
| Budget | ignored, on purpose: spike 9's corpus with a year of records (100,000) and feed (2 million entries): each step under 50 ms, the whole pass under a minute |

## 12. The Gmail test account, acceptance, cleanup

The sprint's last lot (#145), once every other is merged:

- **`gmail::` on the test account**, run on purpose: a notification's
  "Ranger" and "Dans 3 h" sent by the sender and read back from a second
  connection (`Plus tard/<date>` on the mail, the mail out of the inbox);
  their undo; a sign-in refused (the test plays it with a token of its
  own making, never by touching GNOME's account) then GNOME's token again,
  with a gesture and a send made meanwhile reaching Gmail once; pruning
  run on that store, then `hocus-owl check`. The wire's counts end free
  of `EXPUNGE` and `CLOSE`.
- **`CLAUDE.md`**: the new tests (`signin::`, `mailto::`, `prune::`,
  `tips`), the `show` fields, `--sheet`, `--outbox`, `--mailto`, the
  `mailto` handler and `OWL_*` variables this sprint adds.
- **`docs/acceptance/sprint-8.md`**, in French, the maintainer's steps:
  the package installed over his run by hand (section 3.10); a reboot,
  the owl there with no window; a mail to himself, its notification,
  "Ranger" and "Annuler"; the test account's access removed in GNOME's
  Settings, a gesture and a send meanwhile, the notification, given
  back; a send refused, told with the window closed; a `mailto:` link
  from Firefox once chosen in the settings; the owl at 16 px on his bar,
  light and dark; the tips; Tab in the composer; `dpkg -i` of a newer
  build with a send held; then a week of daily use.
- **The cleanup pass** over the sprint's diff (refactors, names, dead
  code), before the pull request to `main`.

## 13. The mockup: its "Au Sprint 8" view

A new view, **"Au Sprint 8"**, between "Au Sprint 7" and "Complète
(v1)": Sprint 7's window and writing, plus this spec. The scenarios this
sprint serves open in it (S5, S6, S7, S9; S4's, S20's and S34's last
steps switch to it):

- **Present**: the notifications of section 1 (as "Complète" had them);
  the reworked owl in the bar's tray and the header, with its dot by
  section 7 (and amber for a sign-in) and its tooltip's lines; S4's
  sign-in notification, its "Se reconnecter", and the account coming
  back by itself; S20's stuck send told with the window closed, its
  click opening Boîte d'envoi; S34's `mailto:` composer with its line
  of what was left out and its De choice; tooltips on icon buttons (S27's step
  "Les infobulles").
- **Its own page, "La chouette"** (the header's button "La chouette,
  en petit"): the variants drawn for #82, kept for the record (section 8:
  the owl stays as it is).
- **Absent**: quiet hours (S11, dropped: its scenario says so), what
  "Complète (v1)" keeps for later (the versions panel, "Ce qui attend").
- **A link** opens it: `#s=4&v=s8&t=light&do=9` (a scenario, the view,
  the theme, its steps), `#p=owl` the owl's page, `&m=c2` (or `c1`, `c3`,
  `c4`) an owl tried everywhere; today's owl by default.

## Choices, confirmed (sections 4 to 12)

The maintainer's choices of 2026-11-25. Asked: 1, 5, 8 and the owl
(still open above, after A, B and C were turned down); the others taken
as recommended.

1. **An expired sign-in is told** for "Me prévient" accounts and any
   account where a gesture or a send of his waits.
2. **The owl turns amber** while an account needs signing in, red still
   winning (as recommended).
3. **A stuck send's notification has no button**: its click opens the
   entry; Renvoyer is chosen in the window (as recommended).
4. **A `mailto:` from the desktop** opens from the current account, De a
   choice until the first keystroke (as recommended).
5. **The desktop alone makes hocus-owl its `mailto:` handler**: the
   package declares `MimeType=x-scheme-handler/mailto;`, he picks
   hocus-owl in his desktop's default applications; hocus-owl writes
   nothing outside its own files and has no setting for it.
6. **A mail read or archived elsewhere** (the phone, an agent) no longer
   lights the dot (as recommended).
7. **A Plus tard return lights the dot**, red when important (as
   recommended).
8. **Kept 30 days**: ended records, the change feed, drafts sent or
   deleted; `z` reaches back 30 days (triage.md section 5 says so).
9. **Spam's headers are kept**, as all mail (as recommended).
10. **A sent message's bytes go 7 days after it left**, its row kept (as
    recommended).

## Choices, confirmed (sections 2 and 3)

The maintainer's choices of 2026-11-25. Asked: 1, 2, 6, 7; the others
taken as recommended.

1. **After an upgrade the background process replaces itself** in place
   (section 3.4), with or without systemd; systemd keeps watch and
   restarts it after a crash. This is what "restarted by systemd when the
   package replaces it" means here.
2. **One autostart entry** starts it with the session, through the unit
   when systemd runs (section 3.2).
3. The package is built by a `dpkg-deb` script of ours.
4. The programs go in `/usr/libexec/hocus-owl/`, only `/usr/bin/hocus-owl`
   on the `PATH`.
5. The version is Cargo's, the build time and the commit: every `dpkg -i`
   is an upgrade.
6. **Turning off the start with the session is the desktop's** start-up
   applications; no switch in hocus-owl.
7. **The first install over the run by hand**: the maintainer reboots or
   stops the old process by its PID, once; nothing coded for it.
8. The package is built and checked on the maintainer's machine, not in
   CI.
9. The launcher's icon is the window header's owl, light strokes on a
   dark rounded tile.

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
