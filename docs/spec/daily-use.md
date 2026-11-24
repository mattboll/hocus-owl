# Sprint 8: daily use

Status: **draft, in part**. Only section 1, **Notifications** (#139),
is written here; its choices are the maintainer's (2026-11-24, "Choices,
confirmed" at the end). The sprint's other
sections (the package, starting with the session, quiet hours and focus
for S11, a sign-in that expires for S4, pruning the journal and the
change feed) come with #136, with the mockup's "Au Sprint 8" view and
the sprint's tickets.

The reference for this section is the mockup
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
| hints | `category` `email.arrived`; `urgency` 1 (normal); `transient` false (it stays in the bell until hocus-owl closes it); `desktop-entry` `hocus-owl` once the package installs it (#136) |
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

## Choices, confirmed

The maintainer's choices of 2026-11-24.

1. One notification per conversation, replaced by its newer mail; more than three at once in one account make one grouped notification, without buttons.
2. A notification shows the sender's name and the subject; a mail set apart, its sender only; never the text.
3. "Plus tard" from a notification is **in 3 hours**, its button "Dans 3 h"; its undo notification says when it comes back ("Revient à 11:52", "Revient demain 0:30" past midnight); the label is the day of that time.
4. Looking at the window closes **only the account shown**'s notifications; the others' stay until that account is shown (switching account in a focused window closes that account's).
5. A window focused on the account means no notification; behind, minimised or on another account, one goes out.
6. "Me prévient" covers the dot and the notifications: no separate switch.
7. A mail over 24 hours old never notifies (after a long time off, the dot says it).
8. A Plus tard return notifies only when its conversation is important.
