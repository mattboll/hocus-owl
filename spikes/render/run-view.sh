#!/bin/sh
# Spike 5: Blitz drawn in an iced window, on a private X server (never the
# live session). Clicks the link, drags across a paragraph, takes a
# screenshot, then times the first pixel of a 300 KB newsletter.
#   ./run-view.sh LINK_X LINK_Y
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=${CARGO_TARGET_DIR:-/home/mbollot/github/hocus-owl-target}/release
lx=$1 ly=$2
base=$(mktemp -d /tmp/hov-XXXX)
mkdir -p "$base/home" "$base/run"
chmod 700 "$base/run"
out="$here/out/view"
mkdir -p "$out"
Xvfb :96 -screen 0 760x980x24 -nolisten tcp >/dev/null 2>&1 &
xpid=$!
vpid=""
trap 'kill $vpid "$xpid" 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:96 HOME="$base/home" XDG_RUNTIME_DIR="$base/run" ICED_BACKEND=tiny-skia READER="$T/reader" NO_AT_BRIDGE=1
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_DISPLAY || true

"$T/hocus-owl-spike-render-view" "$here/out/pages/01-person-reply.mail.light.html" light > "$out/events.jsonl" 2> "$out/view.stderr" &
vpid=$!
sleep 4
rpid=$(sed -n 's/.*"event":"reader","pid":\([0-9]*\).*/\1/p' "$out/events.jsonl" | head -1)
{ echo "viewer netns: $(readlink /proc/$vpid/ns/net)"; echo "reader netns: $(readlink /proc/$rpid/ns/net)"
  echo "reader interfaces:"; tail -n +3 /proc/$rpid/net/dev | cut -d: -f1; } > "$out/netns.txt"
win=$(xdotool search --name "hocus-owl reader spike" | head -1)
eval "$(xdotool getwindowgeometry --shell "$win")"   # X Y WIDTH HEIGHT
top=$((Y + 36))
xdotool mousemove $((X + lx)) $((top + ly)) click 1
sleep 1
import -window root "$out/after-click.png"
# Drag across the first paragraph's first line.
xdotool mousemove $((X + 20)) $((top + 62)) sleep 0.3 mousedown 1 sleep 0.3 mousemove $((X + 200)) $((top + 62)) sleep 0.3 mousemove $((X + 420)) $((top + 64)) sleep 0.3 mouseup 1
sleep 1
import -window root "$out/after-select.png"
kill "$vpid"; wait "$vpid" 2>/dev/null || true

for i in 1 2 3; do
  "$T/hocus-owl-spike-render-view" "$here/out/pages/21-big-newsletter.mail.light.html" light > "$out/big-$i.jsonl" 2>> "$out/view.stderr" &
  vpid=$!
  sleep 4
  kill "$vpid"; wait "$vpid" 2>/dev/null || true
done
echo "base $base"
