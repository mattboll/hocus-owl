#!/bin/sh
# Inside run.sh's fresh Xvfb and environment: a private session bus, its
# own accessibility bus, the spike's list, Orca with a silent speech server
# (its debug log is the evidence), xdotool for keys, an AT-SPI dump.
T=${SPIKE_BIN:-${CARGO_TARGET_DIR:-../target}/release}
OUT=$1
W=$(cd "$(dirname "$0")" && pwd)
eval $(dbus-daemon --session --fork --print-address=1 --print-pid=1 | { read a; read p; echo "DBUS_SESSION_BUS_ADDRESS=$a; BUSPID=$p"; })
export DBUS_SESSION_BUS_ADDRESS
echo "private bus $DBUS_SESSION_BUS_ADDRESS pid $BUSPID"
/usr/libexec/at-spi-bus-launcher --launch-immediately &
LP=$!
sleep 1
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>' >/dev/null
SPIKE_A11Y=1 $T/list 2> $OUT/03-list.log &
APP=$!
sleep 3
PYTHONPATH=$W ORCA_TEST_SPEECH_SERVER_FACTORY=orca_silent orca --replace --debug-file $OUT/03-orca-debug.out > $OUT/03-orca-stdout.log 2>&1 &
ORCA=$!
sleep 6
w=$(xdotool search --name "hocus-owl spike 1" | head -1)
xdotool windowfocus $w 2>/dev/null; xdotool mousemove 900 500 click 1
sleep 2
for k in j j j k; do xdotool key $k; sleep 1.2; done
xdotool key l; sleep 1.5
python3 $W/atspi-dump.py > $OUT/03-atspi-tree.txt 2>&1
kill $ORCA $APP; wait $ORCA $APP 2>/dev/null
kill $LP; wait $LP 2>/dev/null
kill $BUSPID
echo done
