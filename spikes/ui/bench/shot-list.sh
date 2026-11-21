#!/bin/sh
T=${SPIKE_BIN:-${CARGO_TARGET_DIR:-../target}/release}
$T/list &
app=$!
sleep 4
xdotool mousemove 300 400 click 1; xdotool key j j j
sleep 1
import -window root $1/01-list.png
kill $app
