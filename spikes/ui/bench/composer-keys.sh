#!/bin/sh
# Inside run.sh's fresh Xvfb: drive the composer with xdotool, print its
# text after each check (F12), take screenshots.
T=${SPIKE_BIN:-${CARGO_TARGET_DIR:-../target}/release}
IMG=$1
$T/composer &
app=$!
sleep 4
w=$(xdotool search --sync --name "hocus-owl spike 2" | head -1)
xdotool windowfocus --sync $w 2>/dev/null; xdotool mousemove 600 450 click 1
step() { echo "== $1"; }
dump() { xdotool key F12; sleep 0.5; }
clear() { xdotool key ctrl+a BackSpace; sleep 0.3; }

step "ghost shown after Bonjour, then Tab"
xdotool type --delay 60 "Bonjour"; sleep 0.8
import -window root $IMG/02-composer-ghost.png
xdotool key Tab; sleep 0.5; dump
import -window root $IMG/02-composer-accepted.png

step "Escape refuses, then Tab does nothing"
clear; xdotool type --delay 60 "Bonjour"; sleep 0.5; xdotool key Escape; sleep 0.3; xdotool key Tab; sleep 0.3; dump

step "typing more after refusing: no ghost comes back for the same text"
xdotool type --delay 60 " à tous"; sleep 0.3; dump

step "dead keys: dead_circumflex e, dead_acute e, dead_diaeresis i"
clear; xdotool key dead_circumflex e dead_acute e dead_diaeresis i; sleep 0.3; dump

step "compose: Multi_key o e, Multi_key < <, Multi_key > >"
clear; xdotool key Multi_key o e Multi_key less less Multi_key greater greater; sleep 0.3; dump

step "accented letters typed directly"
clear; xdotool type --delay 40 "été, œuvre, ça, «guillemets», Noël"; sleep 0.3; dump

step "copy and paste inside the editor (plain text)"
clear; xdotool type --delay 40 "Copie-moi"; xdotool key ctrl+a ctrl+c End; xdotool key Return ctrl+v; sleep 0.5; dump

kill $app; wait $app 2>/dev/null
