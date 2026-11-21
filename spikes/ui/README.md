# Spikes 1–3: the list, the composer, Orca (iced)

Throwaway code for issues #1, #2 and #3; the reports are in `docs/spikes/`.
One crate, two programs:

- `list`: 50,000 invented conversations, virtualised (`SPIKE_NAIVE=1`:
  all rows built); `SPIKE_A11Y=1` describes the list and a reader to
  AT-SPI (spike 3).
- `composer`: iced's `text_editor` with the grey suggestion after
  "Bonjour" (Tab accepts, Escape refuses); F12 prints the text.

`SPIKE_BENCH=1` makes either measure itself and print one JSON line;
`ICED_BACKEND=wgpu|tiny-skia` picks the renderer.

```sh
cargo build --release
```

## The bench, off the session

`bench/run.sh DISPLAY OUTFILE PROGRAM [ARGS]` runs a program in an Xvfb of
its own, with a fresh `HOME` and XDG directories, no session bus, no GPU
(an empty `/dev/dri` in a mount namespace; wgpu then uses lavapipe), on
CPU cores 0–3. Variables go in through `SPIKE_ENV`; the scripts find the
programs through `SPIKE_BIN` (the absolute `target/release`):

```sh
B=$PWD/../target/release   # or $CARGO_TARGET_DIR/release
SPIKE_ENV="SPIKE_BENCH=1 ICED_BACKEND=wgpu" bench/run.sh 91 list.out $B/list
SPIKE_ENV="SPIKE_BIN=$B" bench/run.sh 92 keys.out $PWD/bench/composer-keys.sh /tmp/img
SPIKE_ENV="SPIKE_BIN=$B" bench/run.sh 93 orca.out $PWD/bench/orca.sh /tmp/orca-out
```

`orca.sh` starts a private session bus, its accessibility bus, the list,
and Orca with `orca_silent.py` as its speech server (no sound at all;
Orca's debug log keeps every "SPEECH OUTPUT"), presses keys with xdotool,
dumps the AT-SPI tree (`atspi-dump.py`), and stops everything by PID.
