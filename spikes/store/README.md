# Spikes 9 and 10: search and the store

Throwaway code; the reports are docs/spikes/09-search.md and
docs/spikes/10-store.md.

```sh
cargo build --release
bench9 fts5 1000000 DIR       # build, measure, query (FTS5)
bench9 tantivy 1000000 DIR    # the same with tantivy
french                        # CONT-52's sentence in both engines
crash10 DIR                   # kill -9 and refused writes at each step
bombs DIR                     # hostile attachments through the worker
```

Run the benchmarks on a few cores (`taskset -c 0-3`, nice): a million
messages make about 1.9 GB of text and 2.2 GB of indexes.
