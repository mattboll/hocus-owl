#!/bin/sh
# Inside run.sh's fresh Xvfb: a private session bus and its accessibility
# bus, the spike with SPIKE_A11Y=1, an AT-SPI read of the editor's text and
# attributes, then Orca with spike 3's silent speech server (its debug log
# keeps every "SPEECH OUTPUT"), keys with xdotool. Stops everything by PID.
T=${SPIKE_BIN:-${CARGO_TARGET_DIR:-../target}/release}
OUT=$1
W=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
eval $(dbus-daemon --session --fork --print-address=1 --print-pid=1 | { read a; read p; echo "DBUS_SESSION_BUS_ADDRESS=$a; BUSPID=$p"; })
export DBUS_SESSION_BUS_ADDRESS
/usr/libexec/at-spi-bus-launcher --launch-immediately &
LP=$!
sleep 1
# dbus-broker activates the registry through systemd, which this sandbox
# does not have: start it ourselves.
/usr/libexec/at-spi2-registryd &
RD=$!
sleep 1
for k in IsEnabled; do
  gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status $k '<true>' >/dev/null
done
SPIKE_A11Y=1 SPIKE_SIZE=16 $T/hocus-owl-spike-rich-editor > "$OUT/a11y-app.log" 2>&1 &
APP=$!
sleep 3
w=$(xdotool search --name "hocus-owl spike 104" | head -1)
xdotool windowfocus "$w" 2>/dev/null; xdotool mousemove 400 300 click 1; sleep 0.5
xdotool key F2; sleep 0.5
python3 "$W/atspi-text.py" > "$OUT/104-atspi-text.txt" 2>&1
PYTHONPATH=$W/../../ui/bench ORCA_TEST_SPEECH_SERVER_FACTORY=orca_silent orca --replace --debug-file "$OUT/104-orca-debug.out" > "$OUT/104-orca-stdout.log" 2>&1 &
ORCA=$!
sleep 6
xdotool windowfocus "$w" 2>/dev/null; sleep 1
for k in Down Down Down Down Up ctrl+Right ctrl+Right shift+Right; do xdotool key $k; sleep 1.2; done
# Orca's "speak text attributes" (Orca+F, Orca being Insert on the desktop layout).
xdotool key ctrl+Home; sleep 1; xdotool key Right; sleep 1
xdotool keydown Insert key f keyup Insert; sleep 2
kill $ORCA $APP; wait $ORCA $APP 2>/dev/null
kill $RD $LP; wait $RD $LP 2>/dev/null
kill $BUSPID
grep -h 'SPEECH OUTPUT' -A1 "$OUT/104-orca-debug.out" > "$OUT/104-orca-speech.txt" 2>/dev/null
echo done
