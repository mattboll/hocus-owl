#!/bin/sh
# Builds hocus-owl's .deb (docs/spec/daily-use.md, section 2): the release
# build of the five programs alone (no test feature in them), with the
# version of section 2.5; the layout of packaging/install.sh; the library
# dependencies dpkg-shlibdeps finds, and those the window opens at run
# time; packed by dpkg-deb, then checked by check.sh. Prints the package's
# path.
#
#   packaging/deb/build.sh [OUTDIR]     (default: CARGO_TARGET_DIR/packages)
#
# Needs dpkg-dev, git, python3 and cargo-about (`cargo install --locked
# cargo-about --features cli`). CARGO names cargo (default cargo).
set -eu
umask 022

top=$(cd "$(dirname "$0")/../.." && pwd)
target=$(realpath -m "${CARGO_TARGET_DIR:-$top/target}")
out=$(realpath -m "${1:-$target/packages}")
cargo=${CARGO:-cargo}

# <Cargo's version>+<UTC build time>.g<commit>: every build a newer
# version, so every dpkg -i is an upgrade.
cargo_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$top/Cargo.toml" | head -n 1)
commit=$(git -C "$top" rev-parse --short=7 HEAD)
version="$cargo_version+$(date -u +%Y%m%d%H%M).g$commit"
revision=1
arch=$(dpkg --print-architecture)

echo "building hocus-owl $version" >&2
(cd "$top" && OWL_VERSION="$version" CARGO_TARGET_DIR="$target" "$cargo" build --release --locked \
    -p owl-cli -p owl-daemon -p owl-window -p owl-reader -p owl-extract >&2)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Where dpkg-shlibdeps expects a package's files, in a source tree of its
# own.
root="$work/src/debian/hocus-owl"
CARGO_TARGET_DIR="$target" "$top/packaging/install.sh" "$root"

# Debian's place for the licence, in its machine-readable format.
mkdir -p "$root/usr/share/doc/hocus-owl"
{
    printf 'Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n'
    printf 'Upstream-Name: Hocus Owl\n'
    printf 'Source: https://github.com/mattboll/hocus-owl\n\n'
    printf 'Files: *\n'
    printf 'Copyright: %s\n' "$(sed -n 's/^Copyright (c) //p' "$top/LICENSE")"
    printf 'License: Expat\n'
    # The licence's text, indented, with its blank lines as " .".
    sed -e '1,/^Copyright/d' -e 's/^$/./' -e 's/^/ /' "$top/LICENSE" | sed '1{/^ \.$/d}'
    # Blitz's style engine, which the reader carries unmodified (decision
    # 0003): the crates deny.toml names one by one.
    printf '\nFiles: usr/libexec/hocus-owl/hocus-owl-reader\n'
    printf 'Copyright: The Servo Project Developers, the Mozilla Foundation\n'
    printf 'License: Expat and MPL-2.0\n'
    printf 'Comment: The reader links, unmodified, these crates under MPL-2.0:\n'
    sed -n 's/^ *{ name = "\([^"]*\)", allow = \["MPL-2.0"\] },$/\1/p' "$top/deny.toml" \
        | tr '\n' ' ' | fold -s -w 70 | sed 's/^/ /;s/ *$//'
    printf '\n Their sources are on crates.io; the rest of the program is Expat.\n'
    # The fonts the window and the reader carry in their programs, under
    # the SIL Open Font License.
    for font in crates/owl-window/fonts/Manrope crates/owl-window/fonts/Unbounded \
        crates/owl-reader/fonts/Literata; do
        printf '\nFiles: %s-*\n' "$font"
        printf 'Copyright: %s\n' "$(sed -n '1s/^Copyright //p' "$top/$font-OFL.txt")"
        printf 'License: OFL-1.1\n'
    done
    printf '\nLicense: MPL-2.0\n'
    printf ' On Debian systems, the full text of the Mozilla Public License 2.0 is in\n'
    printf ' /usr/share/common-licenses/MPL-2.0.\n'
    printf '\nLicense: OFL-1.1\n'
    sed -n -e 's/\r$//' -e '/^-----/,$p' "$top/crates/owl-window/fonts/Manrope-OFL.txt" \
        | sed -e 's/^$/./' -e 's/^/ /'
} > "$root/usr/share/doc/hocus-owl/copyright"
# The licence of every crate in the five programs (opening.md, section
# 5.5), compressed as Debian's policy wants a long document.
(cd "$top" && python3 packaging/deb/third-party.py) | gzip -9n \
    > "$root/usr/share/doc/hocus-owl/THIRD-PARTY.md.gz"

mkdir -p "$root/DEBIAN"
# The autostart entry and the AppArmor profiles are the administrator's
# to change (or hide), kept on upgrade.
printf '%s\n' /etc/xdg/autostart/hocus-owl-daemon.desktop /etc/apparmor.d/hocus-owl \
    > "$root/DEBIAN/conffiles"
install -m 755 "$top/packaging/deb/postinst" "$root/DEBIAN/postinst"
install -m 755 "$top/packaging/deb/postrm" "$root/DEBIAN/postrm"

# What the programs link; the window opens more at run time, which
# dpkg-shlibdeps cannot see: Wayland's client library and xkbcommon
# (winit), Vulkan's loader, EGL and its Wayland library (wgpu). X11's
# (a session without Wayland) are left out. And tzdata, the time-zone
# database the extractor reads an invitation's zones from
# (gmail-misses.md section 6).
printf 'Source: hocus-owl\n\nPackage: hocus-owl\nArchitecture: any\n' \
    > "$work/src/debian/control"
(cd "$work/src" && dpkg-shlibdeps -O \
    debian/hocus-owl/usr/libexec/hocus-owl/hocus-owl \
    debian/hocus-owl/usr/libexec/hocus-owl/hocus-owl-daemon \
    debian/hocus-owl/usr/libexec/hocus-owl/hocus-owl-window \
    debian/hocus-owl/usr/libexec/hocus-owl/hocus-owl-reader \
    debian/hocus-owl/usr/libexec/hocus-owl/hocus-owl-extract) > "$work/shlibs"
depends=$(sed -n 's/^shlibs:Depends=//p' "$work/shlibs")

# Recommends: a Secret Service (the app passwords' keyring), GNOME Online
# Accounts (Gmail's sign-in until Sprint 9), a session bus shared with
# systemd, the portals (the composer's file chooser), and the French and
# English dictionaries the composer's spell-check reads as installed
# (gmail-misses.md section 5). No systemd: the
# unit is inert without it, and the scripts call its tools only when it
# runs (section 2.4).
cat > "$root/DEBIAN/control" <<CONTROL
Package: hocus-owl
Version: $version-$revision
Architecture: $arch
Maintainer: Matthieu Bollot <m.bollot@code-troopers.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f 1)
Depends: $depends, libwayland-client0, libwayland-egl1, libxkbcommon0, libvulkan1, libegl1, tzdata
Recommends: gnome-keyring, gnome-online-accounts, dbus-user-session, xdg-desktop-portal, hunspell-fr, hunspell-en-us
Section: mail
Priority: optional
Homepage: https://github.com/mattboll/hocus-owl
Description: mail client for Gmail accounts, each account apart
 Hocus Owl keeps a full copy of each account on this computer: a
 background process, started with the session, copies and keeps it up,
 and sends every change; the window and an MCP server for the user's own
 agents read the copy. Nothing is ever deleted on a server.
CONTROL

mkdir -p "$out"
deb="$out/hocus-owl_$version-${revision}_$arch.deb"
dpkg-deb --root-owner-group --build "$root" "$deb" > /dev/null
"$top/packaging/deb/check.sh" "$deb" >&2
echo "$deb"
