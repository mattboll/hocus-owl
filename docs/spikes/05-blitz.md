# Spike 5: Blitz in an iced window, and no network while rendering

Issue #5 · 2026-11-21 · code: `spikes/render/` (reader, network proof) and
`spikes/render-view/` (the iced window)

## Answer

- **No network, proven.** On CONT-06's attack mail (every known way to load
  something), neither Blitz nor WebKitGTK 6 with its content filter made a
  single connection; WebKit without the filter made 20, so the listener
  works.
- **Blitz fits inside iced.** A reader process draws the mail into a CPU
  image and hands it over a pipe; the iced window shows it, sends clicks and
  drags back, and draws the link's real target in its own status line. A
  link click and a text selection with copy work. A 300 KB newsletter shows
  in about 90 ms, reader start included.

## No network (CONT-06's test)

Inside a network namespace with only `lo`: a listener on 127.0.0.1:8765,
where every vector of `20-remote-vectors.html` points, and DNS catchers on
127.0.0.53 and 127.0.0.1. Each engine drew the **raw** mail, then the
cleaned page. (`run-network.sh`, `out/network/listener.jsonl`.)

| Run | Connections to the listener |
|---|---|
| Blitz, raw mail | 0 (12 fetches asked of our provider, all refused: stylesheet, `@import`, `@font-face`, `<img>`, iframe, CSS `url()` in background, mask, escaped, uppercase, style attribute, relative via base, a hostname) |
| Blitz, cleaned | 0 (nothing asked) |
| WebKit, raw, **no** content filter (control) | 20: stylesheet, `@import`, font, `<img>`, `srcset`, relative via `<base>`, iframe, SVG `<image>`, table `background`, meta refresh, and nine CSS `url()` forms (background, mask, border-image, list-style, content, cursor, `image-set`, escaped, uppercase) |
| WebKit, raw, content filter | 0 |
| WebKit, cleaned, content filter | 0 |

- Blitz has no network code at all without `blitz-net`; our provider
  answers `data:` only, and refuses everything else **with an empty answer**
  (an unanswered fetch keeps a stylesheet pending forever: no layout).
- WebKit's content filter takes no alternation in its regexes: one rule per
  scheme (`^https?:`, `^wss?:`, `^ftp:`, `^file:`, `^blob:`).
- The namespace has no route, so DNS cannot leave either. **A network
  namespace does not cover Unix sockets**: on this machine `.local` names go
  to Avahi through one (`mdns4_minimal` in nsswitch). The filter and Blitz's
  missing network code stay necessary; the namespace is the third wall.

## Blitz in iced

`spikes/render-view/` (iced 0.14.0, the pin of `spikes/ui/`, tiny-skia)
starts `unshare -r -n reader` and speaks a line protocol with it
(`load`, `click`, `select`). Run on a private X server, driven by xdotool
(`run-view.sh`, `out/view/`).

- **Isolation**: the reader's network namespace differs from the window's
  and holds `lo` only (`out/view/netns.txt`).
- **A link**: the click goes to the reader, which hit-tests and walks up to
  the `<a>`; the window shows "Lien vers https://verrieres-lenoir.example/projet/portail
  · Entrée pour ouvrir" in its own status line, outside the mail (CONT-12,
  CONT-13).
- **A selection**: the drag goes to the reader, which uses Blitz's text
  selection (`find_text_position`, `set_text_selection`,
  `get_selected_text`); the repainted frame shows the highlight, and the
  window copies the text to the clipboard ("Merci pour la v2, elle nous
  convient sur le fond. Deux que").
- Screenshots: `out/view/after-click.png`, `out/view/after-select.png`
  (not committed; copies in `docs/spikes/img/05-*.png`).

Time to first pixel (window process start to the frame shown, three runs):

| Mail | Reader: parse / style + layout / paint | Frame received | Shown |
|---|---|---|---|
| A person's reply (1.3 KB) | 7.9 / 7.2 / 2.0 ms | 21 ms | 29 ms |
| Newsletter, 315 KB raw, 39,000 px tall | 12 / 47–51 / 12–13 ms (top 4,000 px) | 79–85 ms | 89–95 ms |

## Not tested

- **Scrolling a long mail**: only the top 4,000 px are painted; the product
  paints the visible part (tiles) as the reader scrolls.
- **The GPU path** (a shared wgpu device): the CPU image is fast enough at
  these sizes.
- **Keyboard selection, caret, find in page**; forwarding Blitz's AccessKit
  tree into the window's (spike 3 covered ours, not this bridge).
- **WebKitGTK inside iced**: not attempted; it would need an off-screen GTK
  path. If WebKit wins the bake-off, decision 0001's balance moves.
- **A crash test**: the reader dying mid-render should show "show as text";
  not wired (the panic above shows why it matters).
