#!/bin/bash
# Spike 8: the budgeted first copy against a private Dovecot, with crashes.
B=${B:-$HOME/github/hocus-owl-target/release}
S=${S:?store dir}
C=("$B/copy" --plain 127.0.0.1:14143 spike spike-pass --store "$S" --mailbox INBOX --budget-mb 15)
run(){ echo "--- $*"; taskset -c 0-3 "${C[@]}" "$@" 2>&1 | tail -2; }
run --day d1
run --day d1
OWL_DIE_AT=tmp:3 run --day d2
OWL_DIE_AT=fetchlog:5 run --day d2
OWL_DIE_AT=done:7 run --day d2
run --day d2
for i in 1 2 3 4 5; do taskset -c 0-3 "${C[@]}" --day d3 >/dev/null 2>&1 & p=$!; sleep 0.$((RANDOM%9+1)); kill -9 $p 2>/dev/null; wait $p 2>/dev/null; done; echo "--- 5 random kill -9 on day d3"
for d in d3 d4 d5 d6; do run --day $d; done
run --verify
