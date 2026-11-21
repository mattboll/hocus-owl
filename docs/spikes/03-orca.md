# Spike 3 — Orca reads the list and the reader

Issue #3 · 2026-11-21 · decisions 0001, 0003 · code: `spikes/ui` (binary
`list`, with `SPIKE_A11Y=1`)

## Answer

**Yes: our AccessKit tree, handed to AT-SPI by `accesskit_unix`, is read
by Orca.** Orca announces the window, the list with its size, each row as
the selection moves with `j`/`k`, and the reader's link with its kind.
The AT-SPI tree also carries the heading, the paragraph, the table's
headers and cells and the image's alternative text. Two points to look at
in the product: the table's row and column counts, and the heading's level,
did not come out through AT-SPI in this spike.

## What Orca said

From Orca's debug log (`docs/spikes/raw/03-orca-speech.txt`), after the
window opened, then `j`, `j`, `j`, `k`, then `l` (the link takes the focus):

```
'hocus-owl, spike 3'
'Boîte de réception, Travail, 50000 conversations List with 18 items'
'Léa Vidal, Re: Lunch on Friday?, non lu, important, 8:59'
'j'  'Jérôme Benali, Vous souvenez-vous de nous ?, 8:52'
'j'  'Thomas Moreau, Re: Lunch on Friday?, 8:45'
'j'  'Pipelines réussis, GitLab, 18 mails repliés'
'k'  'Thomas Moreau, Re: Lunch on Friday?, 8:45'
'l'  'Browse mode'  'le devis signé link'
```

Each row is read within about 20 ms of its key.

## The AT-SPI tree

`docs/spikes/raw/03-atspi-tree.txt`, read with libatspi on the test's own
accessibility bus:

- `frame` "hocus-owl, spike 3" → `list box` (50,000 conversations) → the
  18 rows on screen as `list item`, each focusable, selectable, the
  current one `selected`.
- `document frame` → `heading`, `paragraph`, `link` "le devis signé" with
  its target `https://example.com/devis-v2.pdf`, `table` "Calendrier" with
  its two `table row`s, `column header`s and `table cell`s, `image` "Plan
  des trois boutiques".

## Limits seen

- **The table's row and column counts read -1** through AT-SPI's table
  interface, though the node sets them. Orca's table navigation (read a
  cell's header, move by row) may need them; to check against AccessKit's
  AT-SPI adapter before the reader is built, and to report upstream if it
  is the adapter.
- **The heading's level** did not show in the attributes read by our dump
  (`level=?`); Orca did not navigate to the heading in this run. To check
  the same way.
- **Only the rows on screen are in the tree** (the list is virtualised):
  the list box says 50,000 but has 18 children. That is how large lists
  are usually exposed; the row's position ("3 of 50,000") should be added
  to each row (AccessKit's position-in-set and set-size).
- "Non lu" and "important" are in each row's name, not as states: simple,
  and Orca reads them. A later choice whether to use states instead.

## How it was run

Never on the maintainer's buses nor speakers:

- Xvfb display of its own; a private `dbus-daemon` as the session bus;
  `at-spi-bus-launcher --launch-immediately` on it, `IsEnabled` set;
- Orca with a silent speech server of our own (a 30-line module set
  through Orca's `ORCA_TEST_SPEECH_SERVER_FACTORY`): no speech-dispatcher,
  no sound; Orca's debug log records every "SPEECH OUTPUT";
- keys with xdotool to that display; every process stopped by its PID.

The scripts are in the spike's README (`spikes/ui/README.md`).
