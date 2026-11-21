# Spikes 4–5: the HTML bake-off and Blitz

Throwaway code (issues #4, #5). Reports: `docs/spikes/04-bakeoff.md`,
`docs/spikes/05-blitz.md`; the comparison page: `docs/spikes/04-bakeoff/`.

```sh
export CARGO_TARGET_DIR=/home/mbollot/github/hocus-owl-target
python3 -I corpus/build.py                 # corpus/build/: the raw mails
cargo build --release                      # through hocus-panda-tools/capped
$CARGO_TARGET_DIR/release/prepare          # out/pages/: what each engine draws
./run-bakeoff.sh                           # out/shots/: Blitz, WebKitGTK 6, reading view
python3 -I compare.py                      # docs/spikes/04-bakeoff/
./run-network.sh                           # out/network/: the no-network proof
(cd ../render-view && cargo build --release)
./run-view.sh 516 162                      # out/view/: Blitz in an iced window
```

Everything runs inside `unshare -r -n` (no route out) with a private X
server, a fresh `HOME` and no session bus; WebKitGTK 6 needs
`libwebkitgtk-6.0-dev`/`gir1.2-webkit-6.0`.

## Adding your own mails

Put HTML mails (the HTML part of a message, saved as `.html`) in
`spikes/render/private/`. That folder is git-ignored: nothing in it is ever
committed. `corpus/build.py` picks them up as P1, P2…, and the next run
adds them to the comparison page (rebuild it locally; do not commit the
screenshots of real mail either).

## What is where

- `src/clean.rs`: the cleaning step every engine gets (ammonia, our CSS
  step in `src/css.rs`, URLs rewritten, the "paper card" page).
- `src/readview.rs`: our plain reading view.
- `src/blitz.rs`: Blitz with a provider that only answers `data:`.
- `src/bin/reader.rs`: the reader process of spike 5.
- `webkit/webkit_shot.py`: WebKitGTK 6 with JavaScript off and a content
  filter (GI from Python, for speed; the product would use the webkit6 crate).
- `net/listen.py`: the listener of the no-network proof.
- `corpus/`: the fixtures, each set with its `SOURCE` and licence.
