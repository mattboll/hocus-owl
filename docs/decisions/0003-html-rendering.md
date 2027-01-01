# 0003 — The HTML reader: a bake-off between Blitz and WebKitGTK, Blitz favoured

Date: 2026-11-21 · Status: **approved** by the maintainer (2026-11-21), after the spikes of Sprint 1

## Question

What draws an HTML mail inside the window, safely and faithfully, in the
dark and light themes?

## What bears on it

- **Opening a mail fetches nothing** (needs §6.6; CONT-06, CONT-07):
  remote images, fonts and tracking stay off until the user asks, by
  construction rather than by filter where possible.
- **No scripts, no forms, no CSS that escapes its box** (CONT-08, CONT-11,
  CONT-12); sanitising is not trusted alone (CONT-09, CONT-10: ammonia
  cleans structure, not CSS).
- **Faithful enough**: real newsletters, Outlook's markup, fixed-width
  layouts (CONT-60); dark mode that does not break mail (CONT-59).
- **Accessible**: the body reaches AT-SPI with headings, links and their
  real targets, tables, image alt text (CONT-63).
- **Inside the iced window** (0001), on Wayland, without a GTK window in
  ours (CONT-61).
- **Permissive dependencies**; MPL and LGPL each need a decision.
- **Fast**: a mail opens instantly with `j`/`k`.

## Proposal

1. **Always**: the HTML is parsed (html5ever), cleaned (ammonia for the
   structure, our own allowlist for CSS properties and values, since
   ammonia does not touch CSS), and every URL rewritten: `cid:` to the
   attachment, everything else to nothing until the user allows remote
   content. Plain text (html2text) is always one key away, and is the
   accessible fallback.
2. **The renderer, favoured: Blitz**, run in a separate reader process
   with no network access (no `blitz-net`, and a network namespace as a
   second wall), its output shown in the iced window as pixels, its
   AccessKit tree forwarded.
3. **The alternative: WebKitGTK 6** in a separate process, JavaScript
   off, `send-request` allowlist, sandbox on (CONT-62), if Blitz loses
   the bake-off on real mail.
4. **The bake-off decides**, judged by the maintainer on screenshots, not
   by us.

Both candidates need a licence decision: Blitz depends on MPL-2.0 crates;
WebKitGTK is LGPL. This note proposes to **accept MPL-2.0 for unmodified
dependencies** (below), which is the smaller exception.

Confidence: low to medium until the bake-off. Blitz fits every
constraint on paper (no network by construction, no GTK, AccessKit, pixels
we can place) but is beta; WebKitGTK renders everything but is heavy and
GTK-bound.

## Options

- **Blitz** (DioxusLabs): HTML/CSS without JavaScript, Stylo (Firefox's
  style engine) for CSS, Taffy for layout, Parley for text, drawing
  through Vello (wgpu) or an "AnyRender" backend; networking only through
  the optional `blitz-net`; AccessKit in `blitz-shell`. "Beta", "many bugs
  and missing features" [V README]. blitz-dom 0.2.4, MIT OR Apache-2.0
  [V crates.io], depends on stylo 0.24.0, cssparser 0.38.0 and selectors
  0.43.0, all MPL-2.0 [V crates.io].
  - For: no network code unless we add it; no GTK; renders to a texture
    (`wgpu_texture` example) [V README]; an accessibility tree.
  - Against: beta; how it does on Outlook's tables and newsletters is
    unknown; how to forward its input (selection, links) into iced is
    work [?].
- **WebKitGTK 6** (webkit6 crate 0.6.1, MIT bindings; the library LGPL)
  [V crates.io]: the engine of GNOME's Web and Geary.
  - For: renders anything; mature accessibility since 2.44 (CONT-63).
  - Against: needs GTK in its process; blocking sub-resources needs a
    web-process extension (`send-request`), and Geary's blocking broke
    once (CONT-62); several processes and their memory [?]; shown inside
    iced only through an off-screen path that is unproven [?] (WPE WebKit
    renders without GTK; its licence is "a mix of LGPLv2 and BSD",
    CONT-61).
- **Servo** (servo 0.8.0 on crates.io, MPL-2.0 [V]; first crates.io
  release 0.1.0 in April 2026, monthly releases since [V servo.org]): a
  full engine with an embedding API and AccessKit grafting (CONT-63).
  - Against: it is the whole engine under MPL, and runs JavaScript
    (turned off, but present); heavier than Blitz for a mail body.
    Behind Blitz, unless Blitz fails on layout.
- **litehtml** through iced_webview_v2 (Apache-2.0 wrapper; litehtml's
  own licence BSD-3-Clause [?]): light, no JavaScript, but limited CSS
  and no accessibility tree [?] (CONT-63).
- **Our own reading view**: sanitised HTML turned into iced's rich text
  (paragraphs, links, lists, images, simple tables). Accessible and
  fast, but newsletters lose their layout. Kept as the "reading mode"
  and the fallback, not as the renderer.
- **wry**: excluded on Wayland (its child web view is X11-only with
  winit, CONT-61).

## MPL-2.0, in plain words

MPL-2.0 is a *file-level* copyleft. If we change an MPL file, that file's
changes must be published under the MPL. Our own files, and the program
as a whole ("a Larger Work"), keep their licence: hocus-owl stays MIT.
When we distribute a binary, its recipients must be told where to get the
MPL files' source, which for unmodified crates is crates.io, named in our
notices. Forks of hocus-owl inherit the same duty for those crates only.

The proposed rule: **MPL-2.0 is allowed for dependencies we use
unmodified**, listed by name in `deny.toml`; patching one means
publishing the patch upstream (no vendored forks, as in Hocuspanda). This
is narrower than accepting the LGPL for GTK and WebKit.

## The maintainer's answers (2026-11-21)

- **MPL-2.0 and LGPL are both accepted for dependencies used
  unmodified**, each listed by name in `deny.toml`. Blitz and WebKitGTK
  both stay in the bake-off; the maintainer judges it on screenshots.
- **The bake-off**: the maintainer looked at the 21 mails and found
  little difference; both renderings suit him. With quality equal, the
  constraints decide: **Blitz**, which has no network code, needs no GTK,
  draws into the iced window and was already favoured. WebKitGTK 6 stays
  the fallback should Blitz fail on real mail later. Its visible faults
  (Arial's replacement font, inline padding, collapsed borders, list
  markers' spacing) become tickets when the reader is built.

## What spikes 4 and 5 found (2026-11-21)

Reports: [04-bakeoff.md](../spikes/04-bakeoff.md),
[05-blitz.md](../spikes/05-blitz.md). Status unchanged until the
maintainer scores the bake-off page.

- **Blitz renders the 21 bake-off mails close to WebKitGTK 6**: same
  layout for tables, columns, media queries, Outlook markup and declared
  dark styles. Its defects seen: font substitution (Arial/Helvetica fall
  back to DejaVu Sans), no padding or background around inline boxes,
  partial `border-collapse`, no gap after ordered list markers.
- **No network, proven** on CONT-06's attack mail inside a namespace with a
  listener: Blitz 0 connections (12 fetches refused by our provider),
  WebKit with its content filter 0, WebKit without it 20.
- **Blitz inside iced works** as planned: a reader process in its own
  network namespace paints a CPU image (vello_cpu); the window shows it,
  sends clicks (the link's real target shown in the client's own status
  line) and drags (Blitz's selection, copied). A 300 KB newsletter shows in
  about 90 ms, reader start included.
- Added to the rules:
  - the reader always gives Blitz a base URL that leads nowhere (without
    one, a relative URL panics) and answers every refused fetch at once,
    with nothing (an unanswered stylesheet blocks layout);
  - the CSS step also drops negative margins below -40 px (they pulled the
    phishing mail's text out of its clipped box);
  - remote-image placeholders keep the declared aspect ratio;
  - our font setup gives Blitz metric-compatible aliases (Arial,
    Helvetica → Liberation Sans or the bundled sans);
  - a network namespace does not cover Unix sockets (Avahi for `.local`
    names): it stays the third wall, behind the cleaning step and an engine
    with no network code (or WebKit's content filter); since 2026-12-18 an
    empty root and a seccomp filter close them too (below);
  - if WebKitGTK is chosen, a wide mail must be scaled down to fit
    (CONT-60): WebKit clips the 700 px table where Blitz fits it.
- Dependencies: Blitz pulls 15 MPL-2.0 crates, all unmodified (stylo
  0.22, stylo_atoms, stylo_derive, stylo_dom, stylo_static_prefs,
  stylo_traits, stylo_taffy, selectors 0.41, cssparser 0.38,
  cssparser-macros, app_units, dtoa-short, to_shmem, to_shmem_derive,
  uluru); no LGPL or GPL crate. WebKitGTK 6 itself is LGPL-2.1, a system
  library. Since Sprint 15, `spellbook` too (MPL-2.0, unmodified, the
  composer's spell-check, gmail-misses.md section 5).

## The workers' confinement (2026-12-18)

The reader, and the extractor (decision 0004) that reads attachments,
parse hostile bytes. A user and a network namespace left them the home
folder and every Unix socket, the background process's among them (the
audit of 2026-12-17, #250). Both now confine themselves with one module,
`owl-confine`, first thing in `main`, while they have one thread and
before they read a byte of their input. Their parent still sets, between
fork and exec, an empty environment, the memory and file-size limits,
`no_new_privs` and the parent-death signal.

- **An empty root.** User, network and mount namespaces of the worker's
  own (its own uid and gid mapped, nothing more); a tmpfs made its root
  by `pivot_root`, the old root detached; the folders it names bound
  read-only at their own paths; the root itself read-only, nothing on it
  runs; every capability dropped. What each sees:
  - the reader: every font it could use unconfined, since a mail's look
    depends on them, and nothing else. The system's: `/etc/fonts`,
    `/usr/share/fontconfig`, `/usr/share/fonts`, `/usr/local/share/fonts`,
    `/var/cache/fontconfig`. The user's, where fontconfig's defaults put
    them: `$XDG_DATA_HOME/fonts` (`~/.local/share/fonts`), `~/.fonts`,
    `$XDG_CONFIG_HOME/fontconfig` and `$XDG_CACHE_HOME/fontconfig`, from
    the variables the window passes it (`HOME` and those three, its only
    environment); nothing else of the home folder. And what a link in a
    font folder leads to out of them, when it is a font file or a folder
    holding some, resolved once at start, never in the home folder (a
    Debian system links MathJax's fonts from `/usr/share/javascript`).
    Each only if it exists;
  - the extractor: the system's time-zone database only
    (`/usr/share/zoneinfo`, `/usr/share/lib/zoneinfo`, `/etc/zoneinfo`,
    each only if it exists), for an invitation's zones (gmail-misses.md
    section 6, amended 2027-01-01 with jiff). Every format it reads is
    parsed from the bytes it is given.
- **No socket, in every layer.** A seccomp filter answers `socket` and
  `socketpair` with EPERM (and refuses system calls of another ABI): the
  workers talk on the pipes they were started with.
- **The fallback: Landlock**, where the system refuses the namespaces
  (Ubuntu's AppArmor restriction, which the .deb's profiles lift for the
  two workers, daily-use.md section 2.8; a kernel without user
  namespaces).
  Every file-system right the kernel knows is handled; only reading is
  allowed, beneath the same folders. TCP and UDP are handled with no port
  allowed, abstract sockets and signals scoped, as the kernel's ABI goes;
  the seccomp filter holds the sockets, or Landlock alone from ABI 9,
  which resolves named Unix sockets as files. The worker says
  `Landlock { errno, abi }`.
- **Refused**: when neither holds (no Landlock, or an ABI under 9 and no
  seccomp), the worker still runs, with its limits, the cleaning step and
  an engine with no network code, and says `Refused`: the reader in its
  `ready`, which the window logs once and passes to `hocus-owl status`;
  the extractor on its first line, `confined WORDS`, which the background
  process logs once.

The workers' tests run each worker's probe (`--confinement-probe`): the
worker confines itself as it does to serve, then tries to read a file in
the test's home folder and to reach a Unix socket where the background
process keeps its own, an abstract one and a new TCP one. A layer the
machine refuses fails the test, named, unless the fallback holds the same
promises; the fallback is also tested on its own.

## What would change it

- Blitz renders fewer than about 17 of the 20 bake-off mails acceptably
  → WebKitGTK (and with it, 0001's balance: GTK in a process of ours).
- The maintainer refuses MPL-2.0 → WebKitGTK (LGPL, also needs a
  decision) or our own reading view only.
- WebKitGTK cannot be shown inside an iced window → if it must win, the
  window's toolkit changes (0001).

## Spikes that settle it

1. **The bake-off.** 20 HTML mails from the fixture corpus
   (pitfalls-content.md: newsletter templates with checked licences,
   Outlook MSO markup written by us, plus the maintainer's real
   newsletters kept in an uncommitted private folder), each rendered by
   Blitz, WebKitGTK 6 and our reading view, light and dark, at the
   reader's width. The maintainer scores them side by side.
2. **No network.** Each candidate in its process: a fixture with every
   remote reference (CONT-06's list); the process holds no socket
   (`/proc/PID/net`, or a network namespace) and nothing is fetched.
3. **Into iced.** Blitz drawn into an iced window (shared wgpu device or
   a CPU image), a link clicked, text selected and copied; time to first
   pixel for a 300 KB newsletter.
4. **Orca** reads a fixture with an h1, a link, a 2×2 table and an alt
   text (CONT-63's test) from the chosen renderer.

## Evidence

- Blitz README: beta, `blitz-net` optional, AccessKit in `blitz-shell`,
  a `wgpu_texture` example, dual MIT/Apache-2.0, `stylo_taffy` also
  MPL-2.0 ([Blitz](https://github.com/DioxusLabs/blitz)). [V]
- crates.io, 2026-11-21: blitz-dom 0.2.4; stylo 0.24.0, cssparser 0.38.0,
  selectors 0.43.0 MPL-2.0; servo 0.8.0 MPL-2.0; webkit6 0.6.1 MIT;
  ammonia 4.2.5; html2text 0.17.4; html5ever 0.40.1. [V]
- Servo on crates.io since 13 April 2026 (0.1.0, an LTS line); monthly
  updates through November 2026 ([blog](https://servo.org/blog/)). [V]
- WebKitGTK 6.0: GTK 4 and libsoup 3, web-process sandbox always on
  (CONT-61); `send-request` is the only way to block sub-resources
  (CONT-62); accessibility of GTK 4 content from 2.44 (CONT-63). [V]
- ammonia cleans HTML structure, not CSS (CONT-09). [V]
