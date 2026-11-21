# Spike 1 — The list: 50,000 conversations in iced

Issue #1 · 2026-11-21 · decision 0001 · code: `spikes/ui` (binary `list`)

## Answer

**iced holds the list, provided the list is virtualised.** With only the
rows on screen built (about 18 of 50,000), what a frame costs does not
depend on how many conversations there are: 1,000 or 50,000 measure the
same. Built naively (every row in one column), the same list takes a
second a frame and 2.5 GB of memory: virtualising is required, and cheap
to do (fixed row height, the scrollable's offset, two spacers).

On Mesa's CPU Vulkan (lavapipe, no GPU at all) the list scrolls at about
130 frames a second; a real GPU can only do better. On iced's pure CPU
renderer (tiny-skia) a full-window redraw at 1600×1000 costs about
140 ms: tiny-skia is a fallback, not the renderer for this window.

## How it was measured

- Xvfb at 1600×1000, a fresh `HOME`/XDG directories, no session bus, the
  GPUs out of reach (an empty `/dev/dri` in a mount namespace), CPU cores
  0–3 only. Never on the maintainer's screen.
- 50,000 generated conversations, French and English, the mockup's row:
  unread dot, avatar, sender, count, red important dot, time, subject —
  snippet; a fold of automated mail every 97 rows. Row height 64 px.
- The program measures itself (`SPIKE_BENCH=1`): 60 warm-up frames, then
  600 frames scrolling 97 px each (a fast flick), then 300 frames with one
  `j` each. A frame's cost is the interval between frames drawn back to
  back (no vsync under Xvfb): update + view + layout + draw.
- Raw output: `docs/spikes/raw/01-list.jsonl`. Screenshot:
  `docs/spikes/img/01-list.png`.

## Numbers

| | wgpu on lavapipe (CPU Vulkan) | tiny-skia (CPU) | naive column, tiny-skia |
|---|---|---|---|
| Conversations | 50,000 | 50,000 | 50,000 |
| Frame while scrolling, p50 / p99 | **7.3 / 10.5 ms** | 138 / 156 ms | 994 / 1,088 ms |
| One `j` (select next), p50 / p99 | **7.6 / 11.2 ms** | 75 / 91 ms | ~630 ms |
| Memory after load | 168 MB (lavapipe's own share is large) | **42 MB** | 2,545 MB |
| First paint, warm | 177 ms | 40 ms | 4.5 s |
| First paint, cold (first run after a build) | ~1.1 s | ~1.0 s | — |
| Generating the 50,000 rows | 11–15 ms | 11–15 ms | 12 ms |

With 1,000 conversations instead of 50,000, tiny-skia measures the same
(153 ms): the cost is drawing the window, not the list's size.

## What it means

- **The list is not a risk for iced.** It needs our own virtualisation
  (iced has no virtual list); the spike's 40 lines show the pattern.
- **Use wgpu.** tiny-skia redraws the whole window on the CPU; it stays as
  the fallback where no GPU works. Even CPU Vulkan is fast enough.
- **Cold start**: about a second on the first run after a build in both
  renderers, then 40–180 ms. The cold part is reading the binary and the
  system's fonts from disk; worth watching in the product (load only the
  fonts used), not a blocker.
- iced's `text` has no ellipsis in this spike: a long line is clipped at
  the row's edge. The product needs an ellipsis (a widget of ours, or
  measuring and cutting).

## To run on a real GPU (the maintainer's machine)

On the maintainer's own session, when convenient (it opens a window for
about 15 seconds, then quits by itself):

```sh
cd ~/github/hocus-owl/spikes/ui && SPIKE_BENCH=1 ICED_BACKEND=wgpu cargo run --release --bin list
```

Read the last line: `frame_p99_ms` under 16.7 means no dropped frame at
60 Hz (with vsync, `frame_p50_ms` sits near the screen's refresh period);
`jk_p99_ms` is one key's cost; `rss_mb` the memory.

### Measured on the maintainer's laptop (2026-11-21, wgpu, its GPU, in its Hocuspanda session)

| Run | First paint | Memory | Frame p50 / p99 / max | j/k p50 / p99 / max |
|---|---|---|---|---|
| First (cold shader cache) | 2,351 ms | 440 MB | 6.06 / 6.86 / 7.05 ms | 6.04 / 6.83 / 6.93 ms |
| Second (warm) | 392 ms | 405 MB | 6.05 / 7.00 / 12.09 ms | 6.07 / 7.86 / 11.54 ms |

Frames are paced by the screen's refresh (p50 ≈ 6 ms), and the worst
frame stays under the 16.7 ms of 60 Hz: no frame dropped while scrolling
50,000 conversations fast. The first start after a build pays the GPU's
shader compilation once (2.4 s); later starts paint in 0.4 s. Memory is
higher than under lavapipe (the driver's buffers): to watch, not a
problem at this size.

## TODO: the Tauri comparison

Not run. Tauri on Linux needs WebKitGTK 4.1's development files
(`libwebkit2gtk-4.1-dev`), which are not installed, and the spike installs
nothing. Once they are, the same 50,000 rows in a virtualised HTML list,
measured the same way, would complete the table. Given the numbers above,
it only matters if iced fails elsewhere (the composer: spike 2).
