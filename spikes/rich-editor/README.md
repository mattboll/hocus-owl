# Spike 13 (#104): rich text in iced's `text_editor`

Throwaway code for richer-writing.md section 4.2; the report is
`docs/spikes/13-rich-editor.md`. One crate, two programs:

- `hocus-owl-spike-rich-editor`: iced 0.14's `text_editor` with the formats
  kept beside the text (`model.rs`), drawn by its highlighter (`hl.rs`); the
  underline drawn by a canvas over the editor from a second cosmic-text
  layout (`under.rs`); the editor described to AT-SPI with AccessKit
  (`a11y.rs`). Keys and variables: see the top of `main.rs`.
- `offer`: puts a text/html flavour on the clipboard (arboard) and serves it.

```sh
cargo build --release
B=$CARGO_TARGET_DIR/release
bench/bench.sh OUTDIR                                              # the keystroke bench
SPIKE_ENV="SPIKE_BIN=$B" ../ui/bench/run.sh 95 shots.out $PWD/bench/shots.sh OUTDIR
SPIKE_ENV="SPIKE_BIN=$B" ../ui/bench/run.sh 96 orca.out $PWD/bench/orca.sh OUTDIR
```

Every run goes through spike 1's `../ui/bench/run.sh`: its own Xvfb, a fresh
`HOME`, no session bus, no GPU, CPU 0–3. `orca.sh` starts a private session
bus, its accessibility bus and the AT-SPI registry (dbus-broker would ask
systemd for it), and Orca with spike 3's silent speech server.
