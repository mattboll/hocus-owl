#!/bin/sh
# Spike 4's renders, all inside a network namespace of their own (no route
# out, `lo` only) with a private X server, a fresh HOME and no session bus.
#   ./run-bakeoff.sh            # inside: unshare -r -n ./run-bakeoff.sh --inside
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" != "--inside" ]; then
  exec unshare -r -n "$0" --inside
fi
T=${CARGO_TARGET_DIR:-/home/mbollot/github/hocus-owl-target}/release
base=$(mktemp -d /tmp/hob-XXXX)
mkdir -p "$base/home" "$base/run" "$base/cache"
chmod 700 "$base/run"
Xvfb :93 -screen 0 1280x1000x24 -nolisten tcp >/dev/null 2>&1 &
xpid=$!
trap 'kill "$xpid" 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:93 HOME="$base/home" XDG_RUNTIME_DIR="$base/run" XDG_CACHE_HOME="$base/cache" \
  XDG_CONFIG_HOME="$base/home/.config" GSK_RENDERER=cairo LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 \
  NO_AT_BRIDGE=1
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_DISPLAY || true
out="$here/out/shots"
mkdir -p "$out"
for theme in light dark; do
  jobs="$base/jobs-$theme.json"
  printf '[' > "$jobs"; sep=''
  for page in "$here"/out/pages/*.mail.$theme.html; do
    slug=$(basename "$page" .mail.$theme.html)
    "$T/blitz_shot" "$page" "$out/$slug.blitz.$theme.png" "$theme" >> "$out/blitz.jsonl"
    "$T/blitz_shot" "$here/out/pages/$slug.read.$theme.html" "$out/$slug.read.$theme.png" "$theme" >> "$out/read.jsonl"
    printf '%s{"page":"%s","out":"%s"}' "$sep" "$page" "$out/$slug.webkit.$theme.png" >> "$jobs"; sep=','
  done
  printf ']' >> "$jobs"
  python3 -I "$here/webkit/webkit_shot.py" "$theme" "$jobs" >> "$out/webkit.jsonl" 2>> "$out/webkit.stderr"
done
echo "done: $out"
