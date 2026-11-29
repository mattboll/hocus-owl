# Sprint 10: the tickets

The milestone "Sprint 10 — Richer writing", in the order to build them.
Their specs: [writing.md](writing.md) for what Sprint 7's MVP cut
deferred (#150, #110, #113, #116; #151 done), #185's issue, and
[richer-writing.md](richer-writing.md) for #102, #103 and #104, once
the maintainer approved it and the mockup's "Au Sprint 10" view. Each
is one agent's lot on a branch `<type>/<name>` from `sprint/10`, merged
into it once the tests of what it changes pass (`CLAUDE.md`, Workflow
and Budget). Sizes: S (an hour or two), M (half a day), L (a day). The
issues exist; #102, #103 and #104 are rewritten from this list once the
spec is approved. Every visible lot's merge shows its screenshots beside
the mockup's for the maintainer to judge.

## What waits outside the repository

| Ticket | Waits on | Whose |
|---|---|---|
| #102 | a signature with a logo set in the Gmail test account's settings, then one mail sent from Gmail's page with it (for the import) | the maintainer |
| #103 | an alias added and verified in the Gmail test account's settings ("Envoyer des e-mails en tant que") | the maintainer |
| #102, #103, #104 | a look on Gmail's page and on the phone at the mails the test account received (the signature, the alias, the formats) | the maintainer, at the acceptance |

## The order

| # | Ticket | Needs | Beside (two at most at once) |
|---|---|---|---|
| — | #151, the display name and a plain signature | — | done, on `sprint/10` |
| 0 | richer-writing.md and the mockup's "Au Sprint 10" view | — | — |
| 1 | #150, the composer's deferred parts | — | #110 or #185 |
| 2 | #110, drafts on the server | — | #150 or #185 |
| 3 | #185, kinetic scrolling | — | any lot (only `ui::wheel`) |
| 4 | #113, agents' drafts through MCP | #110 | #185 |
| 5 | #116, the window: suggestions, agents' drafts, settings | #113, #150 (both touch the composer) | #185 |
| 6 | #102, signatures with an image or HTML | #151, #116 (the settings sheet), spec approved | — |
| 7 | #103, Gmail's send-as aliases | #102 (a signature per address), #110 (a draft's From on Gmail) | — |
| 8 | #104, rich text in the mails written | #102 (the signature's block in the HTML), #110 (the phone's edit), its spike | — |
| 9 | #152, the Gmail test account, acceptance, cleanup | all | — last |

#150, #110 and #185 touch different crates (the window's composer,
`owl-sync`'s sender, the kit's wheel) and can run two at a time. From
#113 on, each lot needs the one before or shares its files, so they run
one after the other; #185 fills the second slot when it is not done.

## 0. The spec and the mockup

**What**: richer-writing.md, these tickets, the mockup's "Au Sprint 10"
view (S42, S43, S44).
**Done when**: the maintainer approved the spec (his choices, confirmed
on 2026-11-29, are in it) and checked the view.
**Size**: M

## 1. The composer's deferred parts (#150)

**What**: writing.md sections 2 and 5 as approved before the MVP cut:
the forgotten-attachment check before sending, a file dropped on the
composer, the lines saying why a recipient is there.
**Done when**: the window's tests and screenshots, both themes and
languages, beside the mockup's "Au Sprint 7" view.
**Size**: M

## 2. Drafts on the server (#110)

**What**: writing.md section 4 in `owl-sync`'s sender: uploads, a
version's Message-ID and references, APPEND then `UID MOVE` to
`\Trash`, the base read first, the conflict, the discard's undo by
re-upload, a plain server without Drafts keeping drafts here.
**Done when**: writing.md section 14's SYNC-12, SYNC-13, SYNC-14,
CONT-37, S16, S17, discard and S30 tests, on Dovecot and through the
Gmail layer.
**Size**: L

## 3. Kinetic scrolling (#185)

**What**: its issue: `ui::wheel` carries a touchpad's motion on after
the fingers lift, stopped by a touch, a notch, a key or a click; none
with reduced motion.
**Done when**: its issue's tests; the maintainer judges it by hand.
**Size**: S

## 4. Agents' drafts through MCP (#113)

**What**: writing.md section 7 in `owl-mcp`: `create_draft`,
`update_draft`, attachments, `read_conversation`'s `drafts`.
**Done when**: its issue's tests through rmcp's client over the bench's
daemon: eighteen tools, none that sends or discards.
**Size**: L

## 5. The window: suggestions, agents' drafts, settings (#116)

**What**: writing.md sections 2, 7 and 8: the recipients' suggestions
(CONT-57), an agent's draft's line and toast, "Aussi préparer des
brouillons", a plain server's Envoi and where its drafts live. "Nom
affiché" and "Signature" are #151's, built.
**Done when**: its issue's tests and screenshots.
**Size**: M

## 6. Signatures with an image or HTML (#102)

**What**: richer-writing.md section 2: a signature per address (choice
1); "Reprendre ta signature de Gmail" (the store's search of Gmail-sent
mail, the block outside quotes, its images named, fetched once by the
window on "La garder"); pasted HTML and "Image…"; the cleaning and what
it removed said; the preview in both themes; the block under the text
in the composer (choice 2); `multipart/related` with a new Content-ID;
the plain part's version; `set_signature`.
**Done when**: section 2.8's tests; `shots::` of the writing settings
beside S42; on the bench, the logo shows in our reader with no request.
**Size**: L

## 7. Gmail's send-as aliases (#103)

**What**: richer-writing.md section 3: the store's query of the From
addresses Gmail wrote, at Google's domains only (choice 5: an address
at another provider never listed, never in De, refused when typed); the
settings' addresses, ticked, typed and
checked by a mail to himself; the De picker and its default; the
signature swapped; `MAIL FROM` and Message-ID at the alias; the check of
the copy's From after each send; a plain server's typed addresses.
**Done when**: section 3.6's tests; `shots::` beside S43.
**Size**: M

## 8. Rich text in the mails written (#104)

**What**: richer-writing.md section 4: first the editor's spike
(section 4.2: a frame per keystroke on 2,000 lines, the underline
drawn over the editor from a second layout and on its glyphs to the
pixel, input methods, Orca; the clipboard's HTML crate under `cargo
deny`), reported to the maintainer before more code if it fails; then
the eight formats beside the text (underline and the five-colour
palette among them, choice 6), the highlighter, the bar and its keys,
the palette's menu, links, paste, "Texte
brut", the message's HTML and plain parts, drafts here and on Gmail
with what the phone's edit dropped said; the formatting bar in the
signature's text too.
**Done when**: section 4.8's tests; `shots::` beside S44; the composer
read with Orca, each format's state said.
**Size**: L

## 9. The Gmail test account, acceptance, cleanup (#152)

**What**: the sprint's `gmail::` tests on the test account (drafts on
Gmail, a send from the alias, the signature's import and a send with
its logo, a draft with formats read back); `CLAUDE.md` updated; the
acceptance steps in French (`docs/acceptance/sprint-10.md`); the cleanup
pass; the code #126 kept for drafts on the server used or removed.
**Done when**: `gmail::` passes on the test account with no `EXPUNGE`
nor `CLOSE`; the acceptance file lists the maintainer's steps, among
them a look on Gmail's page and the phone.
**Size**: M
