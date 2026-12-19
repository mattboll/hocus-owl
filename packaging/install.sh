#!/bin/sh
# Lays out what a package of hocus-owl holds (docs/spec/daily-use.md,
# section 2.2), from a release build already made, into a staging
# directory for the .deb:
#
#   packaging/install.sh DESTDIR
#
#   CARGO_TARGET_DIR  where the programs were built (default target)
#
# The five programs side by side in /usr/libexec/hocus-owl/ (each finds
# the others beside itself), the command alone on the PATH.
set -eu

[ $# -eq 1 ] || { sed -n '2,10p' "$0"; exit 2; }
destdir=$1
here=$(cd "$(dirname "$0")" && pwd)
release=${CARGO_TARGET_DIR:-$here/../target}/release
libexec=/usr/libexec/hocus-owl

for program in hocus-owl hocus-owl-daemon hocus-owl-window hocus-owl-reader hocus-owl-extract; do
    install -D -m 755 "$release/$program" "$destdir$libexec/$program"
done
mkdir -p "$destdir/usr/bin"
ln -s "$libexec/hocus-owl" "$destdir/usr/bin/hocus-owl"
# The launcher's entry; its name is the window's application id.
install -D -m 644 "$here/hocus-owl.desktop" "$destdir/usr/share/applications/hocus-owl.desktop"
# The icon: the SVG and its PNGs, drawn by the daemon's ignored test
# `tray::pixmap::tests::owl_icons` from `mockups/icons/`.
(cd "$here/icons" && find hicolor -type f) | while read -r icon; do
    install -D -m 644 "$here/icons/$icon" "$destdir/usr/share/icons/$icon"
done
# The user service (section 3.1): no [Install], enabled by nobody.
install -D -m 644 "$here/hocus-owl.service" "$destdir/usr/lib/systemd/user/hocus-owl.service"
# The one entry that starts it with the session (section 3.2).
install -D -m 644 "$here/hocus-owl-daemon.desktop" \
    "$destdir/etc/xdg/autostart/hocus-owl-daemon.desktop"
# The AppArmor profiles that let the two workers make their namespaces
# where Ubuntu restricts them (decision 0003); the postinst loads them.
install -D -m 644 "$here/apparmor/hocus-owl" "$destdir/etc/apparmor.d/hocus-owl"
