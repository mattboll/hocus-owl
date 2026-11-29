#!/bin/sh
# bench.sh OUTDIR: the keystroke bench, each run in its own Xvfb through
# spikes/ui/bench/run.sh (fresh HOME, no session bus, no GPU, CPU 0-3):
# both renderers, with the formats (highlighter + overlay) and without.
set -u
OUT=$1
W=$(cd "$(dirname "$0")" && pwd)
BIN=${CARGO_TARGET_DIR:-$W/../target}/release/hocus-owl-spike-rich-editor
mkdir -p "$OUT"
for be in wgpu tiny-skia; do
  for plain in 0 1; do
    SPIKE_ENV="SPIKE_BENCH=1 SPIKE_PLAIN=$plain ICED_BACKEND=$be" \
      timeout 300 "$W/../../ui/bench/run.sh" 94 "$OUT/bench-$be-$plain.out" "$BIN"
    grep '^{' "$OUT/bench-$be-$plain.out"
  done
done
