#!/bin/sh
# Checks a .deb of hocus-owl (docs/spec/daily-use.md, section 2.7): it
# holds the files of section 2.2 and opening.md section 5.5's third-party
# licences, no more and no fewer, with their modes, owned by root; its
# autostart entry and its AppArmor profiles are conffiles; the profiles
# give the two workers' paths their user namespaces, and apparmor_parser
# reads them (parse only, nothing loaded; skipped, and said, without
# it); its launcher entry
# offers it for mailto: links (section 6.3); both entries say the name,
# Hocus Owl (opening.md, section 1), and desktop-file-validate passes
# (skipped, and said, without it); each program answers --version with
# the package's version and names no test switch (OWL_TEST_); lintian
# has nothing to say but packaging/deb/lintian-overrides (skipped, and
# said, without lintian).
# build.sh runs it on the package it builds.
#
#   packaging/deb/check.sh PACKAGE.deb
set -eu

[ $# -eq 1 ] || { sed -n '2,16p' "$0"; exit 2; }
deb=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cat > "$work/expected" <<LIST
-rw-r--r-- ./etc/apparmor.d/hocus-owl
-rw-r--r-- ./etc/xdg/autostart/hocus-owl-daemon.desktop
lrwxrwxrwx ./usr/bin/hocus-owl
-rw-r--r-- ./usr/lib/systemd/user/hocus-owl.service
-rwxr-xr-x ./usr/libexec/hocus-owl/hocus-owl
-rwxr-xr-x ./usr/libexec/hocus-owl/hocus-owl-daemon
-rwxr-xr-x ./usr/libexec/hocus-owl/hocus-owl-extract
-rwxr-xr-x ./usr/libexec/hocus-owl/hocus-owl-reader
-rwxr-xr-x ./usr/libexec/hocus-owl/hocus-owl-window
-rw-r--r-- ./usr/share/applications/hocus-owl.desktop
-rw-r--r-- ./usr/share/doc/hocus-owl/copyright
-rw-r--r-- ./usr/share/doc/hocus-owl/THIRD-PARTY.md.gz
-rw-r--r-- ./usr/share/icons/hicolor/128x128/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/16x16/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/24x24/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/256x256/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/32x32/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/48x48/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/64x64/apps/hocus-owl.png
-rw-r--r-- ./usr/share/icons/hicolor/scalable/apps/hocus-owl.svg
LIST

# Its files (not its directories), each with its mode, owned by root.
dpkg-deb --contents "$deb" > "$work/contents"
if grep -v ' root/root ' "$work/contents"; then
    echo "$deb: files not owned by root" >&2
    exit 1
fi
grep -v '^d' "$work/contents" | awk '{ print $1, $6 }' | LC_ALL=C sort -k 2 > "$work/found"
LC_ALL=C sort -k 2 -o "$work/expected" "$work/expected"
if ! diff -u "$work/expected" "$work/found"; then
    echo "$deb: not the files expected (-), see docs/spec/daily-use.md section 2.2" >&2
    exit 1
fi
# The one name on the PATH leads to the command.
grep -q ' ./usr/bin/hocus-owl -> /usr/libexec/hocus-owl/hocus-owl$' "$work/contents" || {
    echo "$deb: /usr/bin/hocus-owl does not lead to /usr/libexec/hocus-owl/hocus-owl" >&2
    exit 1
}

# The autostart entry is a conffile, and the package says what it needs.
dpkg-deb --control "$deb" "$work/control"
for conffile in /etc/xdg/autostart/hocus-owl-daemon.desktop /etc/apparmor.d/hocus-owl; do
    grep -qx "$conffile" "$work/control/conffiles" || {
        echo "$deb: $conffile is not a conffile" >&2
        exit 1
    }
done
for field in Package Version Architecture Depends; do
    [ -n "$(dpkg-deb --field "$deb" "$field")" ] || {
        echo "$deb: no $field" >&2
        exit 1
    }
done

# Each program says the package's version (without its revision).
version=$(dpkg-deb --field "$deb" Version)
version=${version%-*}
dpkg-deb --extract "$deb" "$work/root"

# The desktop offers it for mailto: links, and hands it the link; choosing
# it is the desktop's (section 6.3).
entry="$work/root/usr/share/applications/hocus-owl.desktop"
autostart="$work/root/etc/xdg/autostart/hocus-owl-daemon.desktop"
for line in 'Exec=hocus-owl %u' 'MimeType=x-scheme-handler/mailto;'; do
    grep -qxF "$line" "$entry" || {
        echo "$deb: the launcher entry has no \"$line\"" >&2
        exit 1
    }
done
# The name people read; the files, the command and the icons keep
# hocus-owl.
for desktop in "$entry" "$autostart"; do
    grep -qxF 'Name=Hocus Owl' "$desktop" || {
        echo "$deb: $(basename "$desktop") is not named \"Hocus Owl\"" >&2
        exit 1
    }
done
# The AppArmor profiles: one for each worker's installed path, unconfined
# but for the user namespaces it may make (decision 0003).
apparmor="$work/root/etc/apparmor.d/hocus-owl"
for worker in hocus-owl-reader hocus-owl-extract; do
    grep -qxF "profile $worker /usr/libexec/hocus-owl/$worker flags=(unconfined) {" "$apparmor" || {
        echo "$deb: no AppArmor profile for /usr/libexec/hocus-owl/$worker" >&2
        exit 1
    }
done
[ "$(grep -cxF '  userns,' "$apparmor")" -eq 2 ] || {
    echo "$deb: the AppArmor profiles do not each allow userns" >&2
    exit 1
}
if command -v apparmor_parser > /dev/null 2>&1; then
    # -Q: parse and compile only, nothing loaded into the kernel.
    [ "$(apparmor_parser -Q -K -N "$apparmor" | LC_ALL=C sort | paste -sd ' ')" \
        = "hocus-owl-extract hocus-owl-reader" ] || {
        echo "$deb: apparmor_parser does not read the two profiles" >&2
        exit 1
    }
    apparmor_parser -Q -K "$apparmor"
else
    echo "$deb: apparmor_parser is not installed: the profiles not parsed" >&2
fi
if command -v desktop-file-validate > /dev/null 2>&1; then
    for desktop in "$entry" "$autostart"; do
        desktop-file-validate "$desktop"
    done
else
    echo "$deb: desktop-file-validate is not installed: skipped" >&2
fi
for program in hocus-owl hocus-owl-daemon hocus-owl-window hocus-owl-reader hocus-owl-extract; do
    said=$(env -i PATH=/usr/bin:/bin "$work/root/usr/libexec/hocus-owl/$program" --version)
    [ "$said" = "$program $version" ] || {
        echo "$deb: $program says \"$said\", not \"$program $version\"" >&2
        exit 1
    }
    # The release build reads no test switch (owl_link::test_switch,
    # docs/dev/reference.md "Test-only features"): no switch's name is
    # left in it, so a new one read without the switch's guard is caught.
    if grep -qF OWL_TEST_ "$work/root/usr/libexec/hocus-owl/$program"; then
        echo "$deb: $program names a test switch (OWL_TEST_…): $(grep -aoE 'OWL_TEST_[A-Z_]*' \
            "$work/root/usr/libexec/hocus-owl/$program" | sort -u | paste -sd ' ' -)" >&2
        exit 1
    fi
done

if command -v lintian > /dev/null 2>&1; then
    tags=$(sed -n 's/^hocus-owl: \([^ ]*\).*/\1/p' "$here/lintian-overrides" | paste -sd, -)
    lintian --fail-on warning,error --suppress-tags "$tags" "$deb"
else
    echo "$deb: lintian is not installed: skipped" >&2
fi
echo "$deb: $(wc -l < "$work/found") files, as expected; named Hocus Owl; each program says $version, no test switch"
