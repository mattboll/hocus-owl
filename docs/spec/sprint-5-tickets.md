# Sprint 5: the proposed tickets

From [window-reading.md](window-reading.md), in the order to build them.
Each is one agent's lot on a branch `<type>/<name>` from `sprint/5`,
merged into it once its tests pass (each new test 20 times in a row
under load). Sizes: S (an hour or two), M (half a day), L (a day).
Written as issues once the spec is approved, and built once Sprint 4 is
on `main` (the query language, the store's search, set apart, the
reading requests). Every visible lot's merge shows its screenshots
beside the mockup's (ticket 7's command) for the maintainer to judge.

Tickets 1, 2, 4 and 5 need nothing of each other and can run side by
side; 3 needs 2; 6 needs 2 and 5; 7 needs 1 and 3; 8, 9 and 12 need 7;
10 needs 5 and 9; 11 needs 9; 13 needs 12; 14 comes last.

## 1. The words catalogue

**What**: `owl-words` (section 3): `Lang` from `LC_ALL`, `LC_MESSAGES`,
`LANG`; `words/fr.toml` and `words/en.toml` compiled by a build script
into typed constants and functions (placeholders, plurals with French's
and English's rules, lists such as months), Hocuspanda's `hocus-words`
read and ported, said so in the merge; French typography (narrow
no-break spaces) applied by the catalogue; dates and times as the
mockup's (`8:31`, `hier`, `mar.`, `19 nov. 2023`, `jeu. 26 nov.`);
Sprint 4's query errors and copy.md section 5's states moved in, keyed
by their codes.
**Done when**: the build stops on a missing key, a stray placeholder, a
plural without its forms, naming them; both files have the same keys;
`Lang` from each variable; the date forms under a fixed clock in both
languages.
**Size**: M

## 2. Facts and migration 0004

**What**: `owl-facts` (section 14): rules as data for automated mail,
written to you directly, the fold's source and title (generic: the
`List-Id`, else the sender's address; never a list of known senders),
authentication from the account's own
server's `Authentication-Results`, deceptive links with a list of
tracking redirectors; fixtures of ours with their `SOURCE`. Migration
0004 (`automated`, `direct`, `fold_source`, `fold_title`, `auth`,
`deceptive_links`, `facts_version`; the addresses index); facts written
with each message's index entry; the rescan of stored messages, newest
first, in small batches on the writer thread.
**Done when**: each rule trips on its fixture and not on its near miss,
French and English (a person in To, in Cc, yourself by the dots rule, a
newsletter, a no-reply invoice, a list's source and title from its
`List-Id`, a sender's without one, a forged
`Authentication-Results` under the server's, a redirector); a version-3
store with rows migrated, every row kept; a kill mid-rescan resumes and
ends with every message at the new version.
**Size**: M

## 3. The daemon's requests for the window

**What**: section 14 on `owl-link` and `owl-daemon`: `accounts` and
`desktop_accounts` with their events (GOA's account signals watched);
`find_server` (Gmail's domains, SRV, MX at Google, `imap.<domain>`, the
candidate tried; a resolver trait the tests replace); `try_sign_in`
with `survey` events and attempts held in memory (password zeroised,
dropped after 30 minutes or with the connection); `add_account` by
attempt; `set_account`, `set_apart_senders`, `set_agents`,
`allow_images`, `reconnect`, `remove_account`, `erase_copy`,
`catch_up`, `fetch_now`, `show_window` (relayed as `show`, or the window
started), `report`, `damaged`; `reason`, `since`, `checked_at` on the
sync status; `images-from` and `kept` in `defaults.toml`; settings
applied at once.
**Done when**: through the link on the bench: nothing written before
`add_account`, and nothing after a dropped attempt; each setting in
`config.toml` and in the `accounts` event; a removal keeping the copy
(store opened read-only, no connection) and one erasing it (folder gone,
keyring item gone, GOA untouched); `fetch_now` counted in the ledger;
`catch_up` on an on-demand account; `find_server`'s order with the
test's resolver; each copy.md section 5 case gives its `reason`.
**Size**: L

## 4. The tray icon

**What**: section 11 in the daemon: a StatusNotifierItem over zbus,
registered with the watcher and again when one appears; the owl's
pixmaps with no dot, a blue one and a red one (16 to 48 px); the dot
from notify accounts' inboxes, after commits, at most once a second;
`Status`, the tooltip from the catalogue; Activate as `show_window`.
**Done when**: a fake watcher on the bench's bus sees the item, and
again after it restarts; seeded mail gives the right dot per presence
(window-only and on-demand never count, folded unread is blue, a direct
unread mail red); the tooltip's lines; Activate sends `show` to a
connected window, or starts the program the test names.
**Size**: M

## 5. The reader process

**What**: `owl-reader` (section 6): `hocus-owl-reader` on Blitz (the
version spike 5 used, or newer), its namespaces (and the report when
refused), limits, empty environment; spike 4's cleaning step with
decision 0003's added rules, read again and ported (said so in the
merge); our fonts and the Arial and Helvetica aliases; the paper card
and declared dark styles; fit to width down to 0.6; the protocol (`load`,
`paint`, `pointer`, `focus_link`, `drop`; `laid_out`, `tile`, `hover`,
`selection`, `error`), the plain view with footnotes, plain text drawn
as generated HTML, hidden characters counted from the layout, links
with `deceptive`, the AccessKit subtree; the client library. Blitz's
other defects seen in spike 4 (inline padding, `border-collapse`, list
markers) reported upstream with their fixtures.
**Done when**: CONT-06's vectors fetch nothing, and the reader's network
namespace differs from the test's whenever it reports one; a click on a
link's spot gives its target, a drag its text; CONT-18's six fixtures
give "Lunch at noon?" and count the rest; CONT-12's escaping boxes stay
in their tiles; the 700 px table fits; the plain view lists real targets
and flags the phishing link; CONT-63's fixture's subtree holds the
heading's level, the link's target, the table's counts, the image's
text; the ignored budget test's numbers are in the merge.
**Size**: L

## 6. The visible text from the reader's layout

**What**: section 14: the daemon runs `hocus-owl-reader --visible` as a
worker, one at a time, at idle priority; `visible_version` 2 redoes
every HTML message newest first (index entry, snippet, facts, set-apart
verdict in one transaction); new mail takes the same path; the worker's
death only marks the message for another try.
**Done when**: CONT-18's fixtures stored through the daemon find
"lunch" and never a hidden word; a stylesheet-hidden password sets the
mail apart as hidden text; a kill mid-rescan resumes; the reader killed
mid-message leaves the message with its old text and retried; the time
for 1,000 HTML fixtures is in the merge.
**Size**: M

## 7. The window's shell and the kit

**What**: `owl-window` (sections 2 and 3): `hocus-owl` without argument
runs it; the daemon started when absent; one window through
`show_window`; the hello, subscriptions, reconnection, the daemon-gone
banner; read-only stores and blobs on blocking threads (hash checked,
`damaged`); our title bar with drag and resize; the theme from the
Settings portal, the account's accent; the bundled fonts with their
notices; the kit's base components (`Text` with ellipsis, `Avatar`,
`Button`, `Banner`, `Pill`, `Line`, `Chip`, `Seg`, `Sheet`, `Choice`,
`Field`, `Facts`) at the mockup's sizes; the mockup's invented world as
an `owl-bench` fixture; the `shots::` screenshot test.
**Done when**: with no daemon the window starts one; a second
`hocus-owl` shows the first and exits; a daemon killed and restarted is
reconnected; a store is never opened for writing (the store's file
unchanged byte for byte after a session of reading); a blob altered on
disk is reported; theme and accent follow a fake portal; the screenshot
test writes the empty window and each base component in both themes.
**Size**: L

## 8. The sidebar and the account states

**What**: sections 4 and 10: rooms in their three groups, their right
side and line; places with their counts; "Régler"; the copy panel
(three steps, estimate, budget, Pause or Reprendre); "Ouvrir dans Gmail"
on Gmail accounts; Alt+1…9; the header's pill and the banners for every
state and reason, with their actions (GNOME's accounts started, Gmail's
settings and app-password pages, the copy's folder, the report);
`catch_up` when an on-demand account is opened; the narrow layout.
**Done when**: through the simulator with a fake link, every state of
section 10's table gives its pill, room line and banner, in both
languages, and each action its request or its portal call; on-demand
opening sends `catch_up`; the screenshots of every state.
**Size**: M

## 9. The list

**What**: section 5: `VirtualList` over a list's entries with heights
by kind, rows filled in pages from the store, reloads keeping the
scroll; `Row`, `DayHeader`, `Fold` (two or more automated
conversations of one source, its title and count, the newest subject on
the line kept for Sprint 6's agent detail; all its mails, opened and
closed);
the inbox, Envoyés, Tout le courrier, "Pas pour les agents"; the red dot
from `direct`; j, k, Enter, `o`, →, ←, `u`, Escape; selection opening
the reader's pane (an empty one until ticket 10).
**Done when**: the visible range from offsets over 50,000 entries; a
`changed` while scrolled keeps the first visible row; folds group by
source only from two conversations on (one alone stays a row) and list
every mail; an important mail is never folded;
j/k walk rows and fold items; the ignored budget test's frame and `j`
numbers are in the merge; screenshots of each list beside the mockup's.
**Size**: L

## 10. The reader in the window

**What**: section 6 on the window's side: the conversation (subject,
lines of fact, messages open and folded, `MessageHead`), the reader's
tiles in a scrollable, its restart and fallback; the status line;
deceptive links' sheet and the OpenURI portal; Tab through links;
selection and Ctrl+C; `t`; remote images once (until the window
closes) and per sender (`allow_images`, only with DMARC pass and not
suspect), fetched by the window's worker; hidden text's line; the three
checks, the box and the lines; attachments' cards, "Ouvrir" and
"Enregistrer…" through the portals; header-only messages and "Le copier
maintenant"; damaged and encrypted mail; "Pas pour les agents" and its
popover.
**Done when**: through the simulator with the reader running: nothing
fetched before a gesture; "toujours" absent without DMARC pass and on
the phishing fixture; a deceptive link opens the sheet, a plain one
calls the fake portal; one check gives a line, two the box and the
chip; an executable attachment only saves, and a save never overwrites;
`fetch_now` sent and the message redrawn whole on `changed`; a killed
reader shows the plain alternative; screenshots of S31's mails and the
newsletter in both themes.
**Size**: L

## 11. Search

**What**: section 7: the header's field, `/`, Enter, Escape; queries
run per account through `owl-store` on blocking threads, all accounts
merged; the head's counts; chips in the mockup's words and their ✕;
the scope `Seg`; year headers with counts; "trouvé dans le texte de…"
in rows and the reader's excerpt (`read_attachment_text`); errors with
their span; the operators' list under an error or no result.
**Done when**: each chip's words for each operator, in both languages;
removing a chip runs the query without its span (the last clears it);
"Tous les comptes" merges newest first and names accounts; S22's
fixture client found by year with counts; `OR` and `31/02/2024` give
their words and spans; offline (the proxy refusing all) searches the
same.
**Size**: M

## 12. Adding an account, and reconnecting

**What**: section 8: the three-step sheet (the desktop's accounts, GNOME's
Settings started and waited for, "Un serveur IMAP" with the server found
from the address and Gmail's app-password line; naming with the survey;
"Avant de copier"; start or "Pas maintenant"), the first-start sheet
without "Annuler", refusals in words under the fields; reconnecting for
GOA and for a password.
**Done when**: through the simulator, a fake GOA and the bench's
Dovecot: an account added by GOA and one by IMAP, each request in order
and nothing written before "Suivant"; closing at step 2 leaves no trace
(configuration, keyring, store); each sign-in refusal's words; "Pas
maintenant" leaves the copy waiting with its banner; a refused sign-in
reconnected both ways; screenshots of each step.
**Size**: M

## 13. Account settings

**What**: section 9: the settings sheet (connection, name, colour, mode,
agents' read rights, the set-apart checks, senders and counts with "Voir
lesquelles", the kill switch), removing with the copy kept or erased,
"Copies gardées" and their own settings (reconnect, erase).
**Done when**: through the simulator and the bench's daemon, each
control sends its request and shows the daemon's answer (the window's
colour follows); the agents' rights reach an MCP client at its next
request; removing kept leaves a readable, searchable copy with no
connection; erasing removes the folder after the second step only;
screenshots of the sheet in each rights setting.
**Size**: M

## 14. Accessibility, the dev commands removed, acceptance

**What**: section 13: the AccessKit tree across the window (rooms,
places, the list's size and positions, folds, the reader's subtree
grafted with namespaced ids, live regions, dialogs), Orca's two gaps
checked against `accesskit_unix` and fixed upstream if they are its;
the keyboard sheet on `?`. Section 15: `dev add-account`, `dev search`,
`dev agents`, `dev set-apart` and `copy pause|resume` removed with their
tests and `CLAUDE.md` paragraphs; the `claude mcp add` line in
`README.md`; `CLAUDE.md` gains the window's and the reader's commands.
The read-only test over all the window's flows; the acceptance steps in
French for the maintainer (`docs/acceptance/sprint-5.md`).
**Done when**: the tree's names, roles, positions and live regions for
the inbox, a fold, the phishing mail and a sheet; the ignored AT-SPI
test shows the heading's level and the table's counts; `hocus-owl`'s
usage has no `dev` nor `copy`; after every flow over Dovecot, each
HIGHESTMODSEQ and flag is unchanged and the journal empty.
**Size**: M
