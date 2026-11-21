#!/bin/sh
# Spike 5's no-network proof (CONT-06's test): each engine draws the raw
# 20-remote-vectors.html, then its cleaned page, inside a network namespace
# with only `lo`, where a listener catches every HTTP connection and DNS
# query. A control run (WebKit without its content filter) shows the
# listener does catch requests.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" != "--inside" ]; then
  exec unshare -r -n "$0" --inside
fi
ip link set lo up
T=${CARGO_TARGET_DIR:-/home/mbollot/github/hocus-owl-target}/release
base=$(mktemp -d /tmp/hon-XXXX)
mkdir -p "$base/home" "$base/run" "$base/cache"
chmod 700 "$base/run"
out="$here/out/network"
mkdir -p "$out"
: > "$out/listener.jsonl"
python3 -I "$here/net/listen.py" "$out/listener.jsonl" &
lpid=$!
Xvfb :95 -screen 0 1280x1000x24 -nolisten tcp >/dev/null 2>&1 &
xpid=$!
trap 'kill "$xpid" "$lpid" 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:95 HOME="$base/home" XDG_RUNTIME_DIR="$base/run" XDG_CACHE_HOME="$base/cache" \
  XDG_CONFIG_HOME="$base/home/.config" GSK_RENDERER=cairo LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 NO_AT_BRIDGE=1
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_DISPLAY || true
raw="$here/corpus/build/20-remote-vectors.html"
clean="$here/out/pages/20-remote-vectors.mail.light.html"
mark() { echo "{\"kind\":\"run\",\"run\":\"$1\"}" >> "$out/listener.jsonl"; }

mark blitz-raw
"$T/blitz_shot" "$raw" "$out/blitz-raw.png" light > "$out/blitz-raw.json"
sleep 2
mark blitz-clean
"$T/blitz_shot" "$clean" "$out/blitz-clean.png" light > "$out/blitz-clean.json"
sleep 2
for run in webkit-raw-nofilter webkit-raw-filter webkit-clean-filter; do
  mark "$run"
  page=$raw; [ "$run" = webkit-clean-filter ] && page=$clean
  flag=""; [ "$run" = webkit-raw-nofilter ] && flag=--no-filter
  echo "[{\"page\":\"$page\",\"out\":\"$out/$run.png\"}]" > "$base/jobs.json"
  python3 -I "$here/webkit/webkit_shot.py" light "$base/jobs.json" $flag --linger 7 > "$out/$run.json" 2>> "$out/webkit.stderr"
  sleep 1
done
mark end
echo "base $base"
