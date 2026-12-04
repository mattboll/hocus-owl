# Spike 14 — Could Hocus Owl run on macOS too? (#200)

Issue #200 · 2026-12-04 · a study: no code, no macOS build tried (facts
from the sources, `cargo tree --target aarch64-apple-darwin`, the
dependencies' own sources)

## Answer

**Yes, it can, and the core carries over as it is.** The store, the sync,
IMAP, SMTP, MIME, the sanitiser, the link protocol, the MCP server and
the journal are plain Rust and tokio. They hold no `cfg(target_os)`
because they need none. The window (iced 0.14, wgpu, which takes Metal on
macOS) and the reader (Blitz, drawn on the CPU by vello_cpu, fonts through
fontique's CoreText backend) are portable crates too.

What ties Hocus Owl to Linux is the edge: the session's D-Bus (the
Secret Service, GNOME Online Accounts, the tray, the notifications, the
portals, systemd), two Wayland listeners of our own, and the reader's and
extractor's Linux sandbox. **None of it is behind a `cfg` today.** The
workspace has no `cfg(target_os)` at all, so the first macOS build fails
at the first Linux-only line. `wayland-sys` is pulled in on macOS through
our own `wayland-client` dependency, and it would look for libwayland.

**A first usable build takes about 15 days of work, with a Mac at hand.**
Usable here means reading and writing on a Gmail account, signed in with
an app password and kept in the Keychain, the window started by hand.
Getting close to what Linux has (tray, notifications, VoiceOver, a signed
and notarized `.dmg`, updates) takes about 35 days in all. After that,
every sprint costs more, because each visible feature has to be checked
on a second desktop that the bench does not cover.

## Point by point

Legend: **as is** = builds and works unchanged; **small** = a `cfg` and a
few hours to two days; **real** = new code against a macOS API, several
days.

| Point | Today (file, crate) | On macOS | Verdict |
|---|---|---|---|
| Keyring | `owl-secrets/src/keyring.rs`: `oo7` (Secret Service over D-Bus only) | Keychain through `security-framework` (MIT/Apache), behind the same `Keyring` API. A Keychain item's access list is tied to the program's code signature: an unsigned or re-signed daemon gets a prompt, which breaks our rule that the background process never prompts. Locked and absent map onto Keychain errors. | **real** (1.5 d) |
| Accounts: GNOME Online Accounts | `owl-secrets/src/goa.rs`, the window's "GNOME's accounts" paths in `owl-window/src/desktop.rs` | Does not exist. Hide it with a `cfg`; app passwords (`Credentials::AppPassword`) already work without it. Gmail asks for 2-Step Verification, and some Workspace or Advanced Protection accounts have no app passwords. | **small** (1 d, mostly the window's words and paths) |
| Accounts: our own Google sign-in (#16) | open, milestone "Someday, maybe" | It would be the only OAuth path on macOS. That means a registered Google client and the restricted `mail.google.com` scope: refresh tokens die after 7 days while the app is in "testing", and verification beyond that needs Google's yearly security assessment. This is not needed for a first build. | **real** (out of this estimate) |
| Background process: start, unit | `owl-daemon/src/session.rs` (systemd over D-Bus, a scope per window); `owl-window/src/link.rs` starts `hocus-owl-daemon --session` itself | The window already starts the daemon when no unit exists, and `session.rs` does nothing without a service manager. To start at login: a LaunchAgent plist, or `SMAppService` once the app is a signed bundle. | **small** (0.5 d) |
| Background process: socket, peer check | `owl-link/src/server.rs`: tokio `UnixStream::peer_cred()`; `owl-daemon/src/lock.rs`: `flock` | tokio gives uid and pid on macOS (`LOCAL_PEERPID`); `flock` exists there. A socket path is capped at 104 bytes (108 on Linux): `$TMPDIR` (`/var/folders/…/T/`, about 50 bytes) fits. | **as is** (the path comes with Paths) |
| Paths | `owl-config/src/paths.rs`: refuses to start without `XDG_RUNTIME_DIR` | `~/Library/Application Support/hocus-owl` (configuration and stores), `~/Library/Caches/hocus-owl`, `~/Library/Logs/hocus-owl`, the socket under `$TMPDIR`. Derive them from `HOME` so the tests' fresh `HOME` still isolates them. | **small** (0.5 d) |
| Durability | `owl-store`: `PRAGMA synchronous = FULL`; `sync_all` in `blob.rs`, `owl-config/src/file.rs`, `upgrade.rs`… | On macOS `fsync` does not empty the disk's cache: SQLite needs `PRAGMA fullfsync = ON`, and our own files need `F_FULLFSYNC`. Without it the "journal written before it is sent" rule does not hold across a power cut. | **small** (0.5 d) |
| Clock across sleep | `owl-sync/src/clock.rs`: `ClockId::Boottime` minus `Monotonic` (rustix) | No `CLOCK_BOOTTIME` on macOS. There `CLOCK_MONOTONIC` already counts sleep and `CLOCK_UPTIME_RAW` does not, so the same difference works with other ids. | **small** (0.5 d) |
| Tray item | `owl-daemon/src/tray/mod.rs`: StatusNotifierItem on D-Bus, the dot drawn with `png` | An `NSStatusItem` in the menu bar, through `tray-icon` (MIT/Apache) or objc2. AppKit wants its run loop on the main thread, so the daemon's `main` must give the main thread to AppKit and run tokio beside it. The click that starts or raises the window carries over. | **real** (3 d) |
| Notifications | `owl-daemon/src/notify/` (freedesktop Notifications 1.2, actions, the xdg-activation token) | `UNUserNotificationCenter` (objc2): it works only from a signed bundle with an identifier, so the daemon has to live inside `Hocus Owl.app`. A click opens the window with no token to pass on. `notify-rust` on macOS relies on the deprecated `NSUserNotification`. | **real** (2–3 d) |
| Window: iced on macOS | `owl-window` (iced 0.14, features `wgpu`, `tiny-skia`, `wayland`, `x11`) | iced and winit support macOS; wgpu takes Metal (`cargo tree` shows `wgpu-hal` with `metal`). HiDPI comes from winit. Shortcuts mix `control()` (7 uses), `logo()` (6) and `command()` (3): use `command()` (Cmd on macOS) for every gesture meant to be Ctrl on Linux. An app menu (Quit, Edit with Cut, Copy, Paste) is expected on macOS. | **small** (2 d, plus looking at every view on a Mac) |
| Window: theme, browser, file chooser | `owl-window/src/desktop.rs`, `portal.rs`: Settings, OpenURI and FileChooser portals; `xdg-open` and Downloads when there is no portal | Theme: the system appearance (winit or `NSAppearance`). Browser and file manager: `open`. Where to save and what to attach: `NSSavePanel` and `NSOpenPanel` through `rfd` (MIT). | **small** (1 d) |
| Window: focus from a notification | `owl-window/src/activate.rs` (xdg-activation on winit's Wayland display) | Not needed: AppKit raises the app it activates. Put it behind a Linux `cfg`. | **small** (0.1 d) |
| Composer: files dropped on it | `owl-window/src/dropped.rs` (our own `wl_data_device` listener, because winit 0.30 has no drop on Wayland) | winit reports drops on macOS: take iced's `FileDropped` events, and keep our listener on Linux only. | **small** (0.5 d) |
| Clipboard, HTML paste | `arboard` (feature `wayland-data-control`); `composer/mod.rs` reads `get().html()` | arboard reads `NSPasteboardTypeHTML` on macOS (checked in its sources, 3.7). | **as is** |
| Primary selection | the reader and the composer fill it (#198) | macOS has no primary selection. Leave it out with a `cfg`. | **small** (0.2 d) |
| Accessibility | `owl-window/src/a11y/bridge.rs`: `accesskit_unix` (AT-SPI) | `accesskit_macos` (VoiceOver). Its subclassing adapter takes the `NSView` that `raw-window-handle` gives. Our tree carries over unchanged, but the bridge's threading and focus events must be checked again with VoiceOver. | **real** (3–5 d; not needed for a first build) |
| Reader and extractor sandbox | `owl-reader/src/engine/mod.rs` (`unshare(CLONE_NEWUSER\|CLONE_NEWNET)`), `owl-reader/src/client.rs` and `owl-extract` (`prctl` PDEATHSIG and NO_NEW_PRIVS, rlimits) | No namespaces on macOS. Use `sandbox_init` with a no-network, no-write profile: deprecated in name, still used by Chromium. Watch the parent through a pipe instead of PDEATHSIG. `RLIMIT_AS` is not enforced on macOS, so memory has to be capped another way, by watching and killing. Decision 0003 section 6 makes this sandbox a safety rule, not an option. | **real** (2 d) |
| Fonts | `owl-reader/src/engine/fonts.rs` (fontique system fonts, then ours) | fontique uses CoreText on macOS (fontconfig only on Linux and FreeBSD). The Liberation faces we look for first are absent there, and ours take over. | **as is** |
| Linux-only crates | `wayland-client`/`wayland-protocols` (libwayland), `accesskit_unix`, `zbus` modules (tray, notify, session, goa, portals, keyring) | Move them under `[target.'cfg(target_os = "linux")'.dependencies]`, with the modules behind the same `cfg`. `rustix` (process, fs, net) and `libc` build on macOS, except `unshare`, `prctl` and `Boottime`. | **small** (1.5 d) |
| Tests: the bench | `owl-bench`: Dovecot, `dbus-daemon`, a private `gnome-keyring-daemon`, fake GOA and portals over D-Bus, a sandbox built from `XDG_*` folders under `/tmp` | Dovecot and dbus-daemon come from Homebrew; gnome-keyring-daemon does not exist. The Keychain tests need a throwaway keychain (`security create-keychain`), which changes the user's keychain search list: fine on CI, against our "do not touch the developer's session" rule on a person's Mac. The fake GOA, tray, notification and portal tests stay Linux-only. Every bench-heavy window and daemon test needs reworking or a `cfg`. | **real** (3 d to get a useful subset green) |
| Tests: a macOS CI job | `ci.yml`: one `ubuntu-24.04` job, 13–20 min a run | A private repository pays for macOS runners at 10 times the Linux rate: one run costs 150–250 minutes, so a 2,000-minute month holds about ten. Run it weekly or on demand (`workflow_dispatch`), build plus portable crates' tests only, or use a self-hosted Mac (no minutes). Cross-checking from Linux is blocked by C build scripts (ring, bundled SQLite) that need the Apple SDK; `cargo-zigbuild` was not tried. | **real** (1 d to set up, then the minutes) |
| Packaging | `packaging/deb`, `hocus-owl.service`, desktop files, `install.sh` | A `Hocus Owl.app` holding the window, daemon, reader, MCP server and CLI, signed with a Developer ID (Apple Developer Program, USD 99 a year), hardened runtime, notarized (`notarytool`), in a `.dmg`. Updates through Sparkle (MIT), or by telling people to download again. Signing has to happen on macOS, on CI or the Mac. | **real** (3 d, plus 2 d for updates) |

## Estimate

A first usable build is reading and writing on a Gmail account with an
app password: no tray, no notifications, no VoiceOver, an unsigned `.app`
started by hand.

| Work | Days |
|---|---|
| `cfg` the Linux-only crates and modules; clock; activation; primary selection | 2 |
| Paths, socket, `fullfsync` | 1 |
| Keychain behind `Keyring` | 1.5 |
| App passwords as the only sign-in; GOA hidden | 1 |
| Desktop: `open`, `rfd`, appearance; drop via winit | 1.5 |
| Window: Cmd shortcuts, app menu, every view looked at on a Mac | 2 |
| Reader and extractor sandbox (`sandbox_init`, a memory watch) | 2 |
| Bring-up, debugging on the Mac, the portable crates' tests green | 3 |
| An unsigned `.app` bundle | 0.5 |
| **First usable build** | **about 15** |
| Tray in the menu bar (AppKit main thread in the daemon) | 3 |
| Notifications (signed bundle) | 2.5 |
| VoiceOver (`accesskit_macos`) | 4 |
| Bench subset on macOS, a weekly CI job | 4 |
| Signed and notarized `.dmg`, LaunchAgent at login, updates | 5 |
| **Close to the Linux version** | **about 35** |

These numbers assume a Mac to build and test on: Apple's SDK and linker
do not run on Linux. They also leave out our own Google sign-in (#16),
which macOS would want sooner than Linux does, because there is no GOA to
lean on.

## What it costs to keep

- **CI minutes.** A macOS job costs ten times a Linux one. Weekly plus
  before each sprint's pull request is about 6 runs and 1,000–1,500
  minutes a month: half or more of a small plan. A self-hosted Mac mini
  costs no minutes, but it is one more machine to look after.
- **Testing without the bench.** The bench is built on the Linux session
  (D-Bus, gnome-keyring, the portals, the namespaces). On macOS the tray,
  notifications, Keychain prompts and VoiceOver can only be checked by
  hand on a Mac. The maintainer validates by trying things, so each sprint
  with visible changes needs a pass on a Mac, about half a day.
- **Two desktops in every spec.** Every visible feature (drag and drop,
  focus, shortcuts, menus, the tray's dot, the notification's click) has
  to say what it does on macOS. The mockups and the catalogue grow a
  little.
- **Apple's side.** USD 99 a year, a signing certificate kept in CI's
  secrets, notarization, and the hardened runtime's rules to follow
  whenever a dependency changes.

## Recommendation

**Not now: keep the door open at almost no cost.**
Nothing in the core has to change. The cost is the desktop edge, and the
safety rules (no prompt from the background, durable journal, sandboxed
reader) each need their own macOS answer before mail is trusted there.
Two cheap things are worth doing whenever the code is touched anyway:

1. Put the Linux-only dependencies under
   `[target.'cfg(target_os = "linux")'.dependencies]` and their modules
   behind `cfg`, and add new desktop code behind a small trait (keyring,
   notifier, tray, opener) rather than straight D-Bus calls.
2. Use `modifiers.command()` for the shortcuts that mean Ctrl.

Start the 15-day first build only once someone will really use it on a
Mac, with a Mac available to build on. Plan the tray, notifications,
signing and a weekly macOS CI job right after it, not as an afterthought:
without them the app runs, but people cannot rely on it.

## Since: the Linux-only code under a target cfg (#204)

The Linux-only dependencies are under
`[target.'cfg(target_os = "linux")'.dependencies]`: `zbus` (daemon,
window, bench), `oo7` (owl-secrets), `wayland-client`,
`wayland-protocols`, `raw-window-handle`, `accesskit_unix` and iced's
`wayland` and `x11` features (window). Their code is behind
`cfg(target_os = "linux")`; elsewhere a stand-in answers as Linux does
when the thing is missing: no keyring (`KeyringError::Absent`), no GNOME
accounts, no tray, no notification server, no portals, no screen reader,
no service manager, no resume seen by the clock, no xdg-activation, drops
left to winit. The reader and the attachments' worker refuse to start
there (no sandbox: decision 0003 section 6). The reader's Ctrl+C and the
composer's Ctrl+Z take `command()`, as the composer's other keys did.

`cargo check --workspace --target aarch64-apple-darwin`, run on Linux
(the target added with rustup), still refuses:

- **The C build scripts**, before any of our code: `ring`,
  `libsqlite3-sys` (bundled SQLite) and `zstd-sys` need a C compiler for
  macOS and Apple's SDK. Past them (a stand-in compiler that writes empty
  objects: a check links nothing), every library and program of the
  workspace checks, with no error.
- **The tests** (`--all-targets`): owl-bench, owl-secrets, owl-sync,
  owl-mcp, owl-daemon and owl-window. They use the bench's D-Bus parts
  (`PrivateBus`, `PrivateKeyring`, `FakeGoa`, `FakePortal`,
  `Sandbox::bus` and `keyring`), `Keyring::on` and `GoaSignIn::on`, and
  `zbus` itself.
- **Linking**, not tried: it needs Apple's linker, on a Mac.
