# Spike 10 — The store survives a crash, a full disk and attachment bombs

Issue #10 · Decision 0004 · 2026-11-21 · Code: `spikes/store/`
(`crash10`, `bombs`, `extract`)

## Answer

The layout of decision 0004 holds: **a raw message is a content-addressed
file (SHA-256, zstd), written temp → fsync → rename → fsync of the
directory, and its SQLite row comes only after.** Killed at any of the
eight steps, or refused by the disk at any of them, the store is
consistent at the next start: no row without its file, every file hashes
to its name, temporary files and orphans are swept. Hostile attachments
only ever cost the extraction worker; the mail is indexed before the
worker runs and the attachment gets a status.

Two lessons for the design:

1. **When SQLite refuses to write, stop writing blobs.** With the disk
   limit reached, our writer kept fetching and writing files whose rows
   could not be committed: up to 394 orphans for 400 messages. They were
   swept at the next start, but on a real full disk that is wasted space
   at the worst moment. The sync must back off (pause the copy, say so)
   on the first `SQLITE_FULL` or I/O error, not carry on message after
   message.
2. **The orphan sweep must not race the writer.** A file written and not
   yet named by a committed row is an orphan for a moment by design. The
   spike sweeps at start, alone. In the product the sweep runs in the one
   writer process (decision 0004's "one writer"), or only touches files
   older than the oldest open write.

## kill -9 at each step

The writer is a child process that sends itself SIGKILL at the given
step of its third message (exactly what `kill -9` does at that moment);
the parent then opens the store as the next start would, and writes five
more messages.

| step | rows | tmp removed | orphans swept | missing | bad hash | 5 more after |
|---|---|---|---|---|---|---|
| tmp created | 2 | 1 | 0 | 0 | 0 | 7 rows, 0 missing |
| half written | 2 | 1 | 0 | 0 | 0 | 7 rows, 0 missing |
| written | 2 | 1 | 0 | 0 | 0 | 7 rows, 0 missing |
| file synced | 2 | 1 | 0 | 0 | 0 | 7 rows, 0 missing |
| renamed | 2 | 0 | 1 | 0 | 0 | 7 rows, 0 missing |
| dir synced | 2 | 0 | 1 | 0 | 0 | 7 rows, 0 missing |
| in transaction | 2 | 0 | 1 | 0 | 0 | 7 rows, 0 missing |
| committed | 3 | 0 | 0 | 0 | 0 | 8 rows, 0 missing |

**Kill -9 from outside at random moments**: 40 kills of a writer
streaming messages (5–255 ms after its start), on one store, each
followed by the start-time check: 2,869 rows, every file present and
hashing right, every row's bytes identical to what was written
(re-generated and re-hashed); 11 temporary files and 13 orphans cleaned
along the way. Total 6.3 s.

## The disk refuses

Three ways, since a full filesystem cannot be made without root (no
tmpfs, no loop mount):

- **"No space left" (ENOSPC) injected** at each step of one message, the
  writer going on: the message is refused, the four others are written,
  the temporary file is removed at once; a refusal after the rename
  leaves one orphan, swept at the next start; never a row without a
  file.

  | step | written / refused | rows | tmp left | orphans | missing |
  |---|---|---|---|---|---|
  | tmp created | 4 / 1 | 4 | 0 | 0 | 0 |
  | half written | 4 / 1 | 4 | 0 | 0 | 0 |
  | written | 4 / 1 | 4 | 0 | 0 | 0 |
  | file synced | 4 / 1 | 4 | 0 | 0 | 0 |
  | renamed | 4 / 1 | 4 | 0 | 1 | 0 |
  | dir synced | 4 / 1 | 4 | 0 | 1 | 0 |
  | in transaction | 4 / 1 | 4 | 0 | 1 | 0 |

- **A real limit from the kernel**: `RLIMIT_FSIZE` on the writer (writes
  past the size fail with EFBIG, on our blobs and on SQLite's database and
  WAL files alike). With 200 KB, 1 MB and 3 MB limits, the writer got 6,
  27 and 72 messages in before SQLite answered "disk I/O error" to every
  later commit. At the next start: those rows only, 0 missing, 0 bad; the
  blobs written meanwhile (394, 373, 328) swept as orphans. Without the
  limit, 20 more messages went in, and every row's bytes re-hashed as
  written.
- **SQLite full** (`PRAGMA max_page_count`): 43 messages written, then
  256 refused with the database full, each after its blob was durable;
  at the next start, 43 rows, 256 orphans swept, nothing missing.

## Hostile attachments

The mail row and its subject's index entry are committed first; then the
`extract` worker runs on the attachment with `RLIMIT_AS` = 1 GiB,
`RLIMIT_CPU` = 10 s and a 15 s wall-clock timeout, its output capped at
2 MB. "Our checks off" shows what the rlimits alone catch.

| attachment | our checks | the worker | time | mail found | attachment's status |
|---|---|---|---|---|---|
| diagnostic.pdf (French text) | on | text extracted | 20 ms | yes | text, searchable |
| rapport.docx | on | text extracted | 20 ms | yes | text, searchable |
| recursive.pdf (a form drawing itself) | on | died: stack overflow (SIGABRT) | 20 ms | yes | worker died |
| bomb.docx (1 MB → 1 GiB) | on | refused: ratio 1028 | 20 ms | yes | zip bomb |
| bomb.docx | off | refused: out of memory (RLIMIT_AS) | 100 ms | yes | out of memory |
| huge.png (100,000 × 100,000 declared) | on | refused, not decoded | 20 ms | yes | image too large |
| huge.png | off | died: allocation failed (SIGABRT) | 20 ms | yes | worker died |

The extracted text is searchable: `energetique` finds the diagnostic,
`ete association` the report. The main process survived every case.

- pdf-extract (MIT) **overflows its stack on a recursive form XObject**:
  the worker process is what makes it safe; it should not run in the
  sync process. Worth an upstream issue.
- Declared zip sizes can lie: with our checks on, the entry is also read
  through `take(limit + 1)`, so a forged header cannot get past the cap.
  Not tested with a hand-forged header.

## Not tested, and why

- **A real full filesystem**: needs root (tmpfs or a loop mount). ENOSPC
  was injected in our code, and the kernel's EFBIG (RLIMIT_FSIZE) gave a
  real refusal from the system on every file, SQLite's included. A test
  on a small loop device belongs in CI, where root is available.
- **Power loss** (as opposed to a killed process): fsync's guarantees are
  the kernel's and the disk's; kill -9 proves the order of our writes,
  not the hardware.
- **Office files other than DOCX**, nested archives, encrypted PDFs, OCR:
  out of this spike's scope; the worker's pattern covers them.
