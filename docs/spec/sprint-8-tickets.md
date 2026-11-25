# Sprint 8: the tickets

From [daily-use.md](daily-use.md), in the order to build them. Each is
one agent's lot on a branch `<type>/<name>` from `sprint/8`, merged into
it once its tests pass (each new test 20 times in a row under load
when it depends on time or concurrency, 5 times otherwise, as
`CLAUDE.md` says). Sizes: S (an hour or two), M (half a day), L (a
day). The issues exist; each is rewritten from this list once the
spec's sections 4 to 13 are approved and the mockup's "Au Sprint 8"
view checked. Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## Done

| Ticket | What | State |
|---|---|---|
| 8.1, #136 | The spec and the mockup | sections 1 to 3 approved and built; sections 4 to 13 and "Au Sprint 8": this lot, for approval |
| 8.2, #137 | The package (section 2) | done, with 8.3 (#163) |
| 8.3, #138 | Starting with the session, after an upgrade (section 3) | done (#163) |
| 8.4, #139 | Notifications for important mail (section 1) | done (#158) |
| 8.5, #140 | Quiet hours and focus (S11) | dropped on 2026-11-25: the desktop's do-not-disturb |
| #133 | The owl's click by the window's state | done (#160) |

## The order

Tickets 1, 3, 4, 5, 6 and 8 need nothing of each other and can run side
by side; 2 needs 1 (the dot's amber); 7 needs the maintainer's choice
of an owl (the spec's last choice to confirm); 9 comes last. The store's migrations
are numbered in that order: 0011 (ticket 1), 0012 (ticket 3), 0013
(ticket 8); a lot that lands before another takes the next number.

## 1. The owl's dot: what is new since you last looked (#132)

**What**: section 7: migration 0011 (`messages.arrived_at`,
`meta.looked_at`, only adds); keeping up and Plus tard's returns write
`arrived_at`; the writer writes `looked_at` in every "Me prévient"
store on `window_state {focused: true}`, once a minute at most; the
tray's `Look` counts new mail (unread, in the inbox, after `looked_at`)
instead of unread mail, red, blue or none; the tooltip's lines
("Travail : 3 nouveaux, dont 1 important", "rien de nouveau"), French
and English in the catalogue; the owl's click opening the account with
new important mail, else new mail; section 3.5's handover keeps no
"new since". window-reading.md section 11 already says it is amended.
**Done when**: section 7.4's `tray::` tests pass; the maintainer sees
the dot go out when he looks at the window, his mail still unread.
**Size**: M

## 2. A sign-in that expires, said and recovered (#141)

**What**: section 4: the background process tells an account entering
*needs sign-in* once per episode (section 4.1's accounts: "Me prévient",
or one where a gesture or a send waits; none while a window is focused
on it), with section 4.2's summary, body and "Se reconnecter"; closed
when signed in again, looked at, removed; the dot's amber and the
tooltip's "à reconnecter" (on ticket 1's `Look`); following GNOME's
account (`PropertiesChanged`, `InterfacesAdded`) to sign in once by
itself; `show {sheet: "reconnect"}` and the window's `--sheet
reconnect`; the catalogue's words for each reason.
**Done when**: section 4.7's `signin::` tests pass, among them a
gesture and a send made while refused reaching Dovecot and the
responder once after `sign_in_again`, with no `reconnect`.
**Size**: M

## 3. A send stuck or refused while the window is closed (#142)

**What**: section 5: migration 0012 (`outbox.told_at`, cleared when the
entry moves); a notification when an entry reaches `rejected` or
`not_found`, in every account mode, none while a window is focused on
the account, once per state reached; summary and body without an
address nor the server's words; no button; closed when the entry moves
on or he looks; `show {place: "outbox", outbox}` and the window's
`--outbox ID`, selecting the entry's bar.
**Done when**: section 5.4's tests pass: a 550 at `RCPT` and a cut
after the dot not found in All Mail each notify once with no window;
`queued`, `deferred` and a copy found notify nothing.
**Size**: S

## 4. `mailto:` links and the desktop's mail handler (#143)

**What**: section 6: `owl-compose`'s `mailto` reading (to, cc, subject,
body only; what was left out, by kind); `draft_open`'s `mailto`; the
reader's `mailto:` links clickable, "Écrire à …" on hover, the
deceptive sheet first; the composer's line "Pas repris de ce lien : …"
until the first keystroke; `hocus-owl mailto:…`, `show_window {mailto}`,
`show {mailto}` and the window's `--mailto`; De a choice for a link from
the desktop until the first keystroke; the desktop file's `Exec=hocus-owl
%u` and `MimeType=x-scheme-handler/mailto;` (the maintainer's choice:
the user picks hocus-owl in his desktop's default applications;
hocus-owl writes nothing outside its own files, and has no setting for
it).
**Done when**: section 6.4's tests pass; `xdg-open 'mailto:…'` opens the
composer on the maintainer's desktop once he chose hocus-owl in its
default applications.
**Size**: M

## 5. Tooltips (#130)

**What**: section 9: the kit's icon-only constructors take their words;
every control without words gets `ui::tip` with its words and key, a
control with words whose key is not drawn its key; the key joins the
AccessKit description.
**Done when**: `accessible::` finds a name on every button of the main
views, the composer and the sheets, and a description with its key
where it has one; `shots::tips` in both themes.
**Size**: S

## 6. Tab in the composer (#131)

**What**: section 10: the focus order À, Cc, Cci, Objet, the text, the
files, Joindre, Supprimer, Fermer, Envoyer, and back with Shift+Tab;
Tab leaving the text; a recipient typed made a chip on Tab; the opening
focus.
**Done when**: section 10's `composer::` tests pass.
**Size**: S

## 7. The owl, at small sizes (#82)

**What**: section 8: the owl the maintainer picked (section 8.2, the last choice to confirm) as the
tray's pixmaps (filled shapes in `tray/pixmap.rs`'s coverage code, the
dot rimmed, its corner cut), the window header's tile, the
notifications' 48 px badge, and the launcher's SVG and PNGs under
`packaging/icons/` (drawn again by the ignored test); `tray::pixmap`
writing its sheets on a dark and a light bar.
**Done when**: the maintainer recognises it at 16 px on his own bar,
light and dark, from the sheets and on his desktop (#82).
**Size**: M

## 8. Pruning (#144)

**What**: section 11: migration 0013 (`changes.at`, `meta.feed_floor`,
`outbox` rebuilt so `blob` may be NULL, every row kept); owl-store's
pruning of ended records (30 days, with every exception of section
11.1), the change feed (30 days, never past the background process's
own cursors, `old_cursor` below the floor), drafts sent or discarded
(30 days), a live draft's old versions, sent and cancelled entries'
bytes (7 days, rows kept), the fetch log (48 hours), then the blobs no
row names; on each store's writer in steps of 500 rows, 10 minutes after
the start and every 24 hours, never during a first copy; `Step::Prune`
in `faults`; the log and `hocus-owl status`'s line.
**Done when**: section 11.3's `prune::` tests pass, no message row ever
removed and `hocus-owl check` passing after; the budget test on spike
9's corpus under 50 ms a step.
**Size**: M

## 9. The Gmail test account, acceptance, cleanup (#145)

**What**: section 12: the `gmail::` tests for a notification's "Ranger"
and "Dans 3 h", their undo, a sign-in refused then given again with a
gesture and a send meanwhile, pruning on the test account's store;
`CLAUDE.md` with this sprint's tests, link fields, window flags and
variables; `docs/acceptance/sprint-8.md` in French; the cleanup pass
over the sprint's diff.
**Done when**: `gmail::` passes on the test account with no `EXPUNGE`
nor `CLOSE`; the acceptance file lists the maintainer's steps.
**Size**: M
