#!/bin/sh
# Inside run.sh's fresh Xvfb: screenshots at three sizes in both themes and
# after a resize; then dead keys and compose typed inside a bold run, and a
# paste of text/html offered by `offer`. F12 makes the spike print its
# first lines and their runs (in OUT/ime.log).
T=${SPIKE_BIN:-${CARGO_TARGET_DIR:-../target}/release}
OUT=$1
mkdir -p "$OUT"
win() { xdotool search --sync --name "hocus-owl spike 104" | head -1; }

shot() { # SIZE THEME NAME [NARROW_WIDTH]
  SPIKE_SIZE=$1 SPIKE_THEME=$2 $T/hocus-owl-spike-rich-editor > "$OUT/app-$3.log" 2>&1 &
  app=$!
  w=$(win); sleep 2.5
  import -window "$w" "$OUT/104-$3.png"
  if [ -n "${4:-}" ]; then
    xdotool windowsize "$w" "$4" 560; sleep 1.5
    import -window "$w" "$OUT/104-$3-narrow.png"
    xdotool windowsize "$w" 900 700; sleep 1.5
    import -window "$w" "$OUT/104-$3-wide-again.png"
  fi
  kill $app; wait $app 2>/dev/null
}
for size in 13 16 20; do
  for theme in dark light; do shot $size $theme $size-$theme; done
done
shot 16 dark resize 520

SPIKE_SIZE=16 $T/hocus-owl-spike-rich-editor > "$OUT/ime.log" 2>&1 &
app=$!
w=$(win); sleep 2.5
xdotool windowfocus "$w" 2>/dev/null; xdotool mousemove 400 300 click 1; sleep 0.3
echo "== F2, then dead keys and compose inside the bold run" >> "$OUT/ime.log"
xdotool key F2 dead_circumflex e dead_acute e dead_diaeresis i Multi_key o e; sleep 0.3
xdotool key F12; sleep 0.5
echo "== Backspace twice, Delete once" >> "$OUT/ime.log"
xdotool key BackSpace BackSpace Delete; sleep 0.3; xdotool key F12; sleep 0.5
import -window "$w" "$OUT/104-ime.png"
$T/offer > "$OUT/offer.log" 2>&1 &
offer=$!
sleep 1
echo "== Ctrl+V with text/html offered" >> "$OUT/ime.log"
xdotool key ctrl+v; sleep 1; xdotool key F12; sleep 0.5
kill $offer $app; wait $offer $app 2>/dev/null
echo done
