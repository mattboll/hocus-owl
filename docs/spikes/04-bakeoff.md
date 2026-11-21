# Spike 4: the HTML bake-off

Issue #4 · 2026-11-21 · code: `spikes/render/` · page:
[`04-bakeoff/index.html`](04-bakeoff/index.html)

## Answer

Blitz draws real mail almost as WebKitGTK 6 does: on 21 mails it lays out
every table, column, media query and dark style the way WebKit does; the
visible differences are fonts, padding on inline links, collapsed table
borders and list markers. **The maintainer's scores decide** (rule of
decision 0003: Blitz wins if it renders about 17 of 20 acceptably); my
first impression is that Blitz passes, with four defects to work around.

## How it was made

- **21 mails** (`spikes/render/corpus/`): 3 Cerberus newsletters and a
  Lee Munroe transactional mail (MIT), 8 Postmark templates (MIT, filled
  with invented values), 8 written by us (a person's reply, Outlook MSO
  markup, a transparent dark logo, a mail with its own dark styles, a
  700 px table with a 300-character URL, a phishing mail, a French club
  newsletter, CONT-06's remote vectors) and a 300 KB newsletter (Cerberus
  repeated, for spike 5). MJML's templates were left out: their repository
  grants no licence.
- **The same cleaning for every engine** (`src/clean.rs`): ammonia for the
  structure; our CSS step on cssparser (property allowlist, every URL
  dropped, `@import`/`@font-face` dropped, selectors scoped,
  `position:fixed` made static, negative margins below -40 px dropped);
  remote images replaced by grey boxes of their declared size, `cid:` parts
  turned into `data:` URLs. The mail sits on a white "paper" card in both
  themes unless it declares its own dark styles (CONT-59).
- **Three views**, 656 px wide (the mockup's reader), light and dark:
  Blitz 0.3.0-beta.4 (CPU raster, vello_cpu), WebKitGTK 6 2.54.3
  (JavaScript off, a content filter blocking every network scheme), and our
  reading view (the mail reduced to headings, paragraphs, lists, quotes and
  links, in the client's typography; drawn with Blitz here, by iced in the
  product).
- All renders inside a network namespace with no route, on a private X
  server, a fresh `HOME`, no session bus.

## First impressions (the maintainer's scores decide)

| | Blitz | WebKitGTK 6 | Reading view |
|---|---|---|---|
| Newsletters (Cerberus, Postmark, club) | Same layout as WebKit | Reference | Readable, layout gone |
| Outlook MSO markup | Same | Same | Readable |
| Dark: own dark styles (16), transparent logo (15) | Right: dark styles applied; logo stays on the light card | Same | Readable |
| 700 px table (17) | Fits (honours our `max-width:100%`) | Overflows and is clipped on the right | Wraps |
| Phishing (18) | Fake banner inline, not over the client; hidden text hidden | Same | Shows "texte caché par une classe" (only inline styles are checked) |
| Fonts | Falls back to DejaVu Sans for Arial/Helvetica (no fontconfig aliases) | Liberation Sans via fontconfig | Our serif |

Blitz's defects seen:

1. **Font substitution**: Arial and Helvetica fall back to DejaVu Sans,
   wider than the metric-compatible Liberation Sans WebKit picks. Fix on our
   side: give Blitz's font context our own aliases.
2. **Padding and background of inline elements** are not drawn around the
   text box: the phishing mail's yellow "button" link loses its padding.
3. **`border-collapse`** is partial: Postmark's receipt table shows rules
   broken at the column boundaries.
4. **Ordered list markers** have no gap ("1.Le délai…").

Speed (all 42 renders): Blitz parse + style + layout + paint median 13 ms,
max 68 ms (the 300 KB newsletter); WebKit's `load-changed: finished` median
6 ms, max 67 ms (painting not included).

## What the cleaning step showed

- Without a base URL, Blitz **panics** on a relative URL (found on the raw
  attack mail). Without an answer to a refused fetch, a stylesheet stays
  "pending" and the document is never laid out. Both are handled in
  `src/blitz.rs`; both argue for the separate reader process.
- A declared height on a remote image with a reduced width gives a tall grey
  box (Cerberus' hero): the placeholder should keep the declared aspect
  ratio (generate it at the declared size).
- The reading view must also apply stylesheet-based hiding (`.hide{display:none}`),
  not only inline styles, before it serves as the agents' text (CONT-18).

## Not done

- **The maintainer's own newsletters**: none yet. Put them in
  `spikes/render/private/` (git-ignored) and rerun (README there).
- **Remote content allowed**: only the default (images off) was rendered.
- **Memory of WebKit's processes**: not measured.
- **Scaling a wide mail down to fit** (CONT-60's rule): not implemented;
  WebKit needs it (mail 17).
