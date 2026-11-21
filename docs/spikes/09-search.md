# Spike 9 — Search at a million messages: SQLite FTS5 against tantivy

Issue #9 · Decision 0004 · 2026-11-21 · Code: `spikes/store/`
(`bench9`, `french`)

## Answer

**Keep SQLite FTS5**, as decision 0004 proposed. At a million messages it
is within every bound the decision set (queries under 300 ms, an index
smaller than the text), and it keeps the message and its index entry in
one transaction, so there is no catch-up logic after a crash (CONT-55).
tantivy is 20 to 60 times faster on queries and half the size, and stays
the fallback if search-as-you-type or ranking is ever wanted.

French works in both engines **with our folding step** in front
(NFD → accents dropped, œ → oe, apostrophes as spaces, elided articles
dropped from queries): every CONT-52 query finds the sentence. FTS5 alone,
without our step, already folds accents even in NFD text, but misses the
ligature: `oeuvre` does not find `Œuvre`.

## The corpus

A deterministic synthetic corpus (`spikes/store/src/corpus.rs`): 60 %
French, 40 % English, Zipf-distributed words over a 120,000-word
vocabulary, bodies log-normal (median 110 words, up to 3,000), one
message in five with an attachment's text (median 400 words, up to
20,000), 5,000 senders, dates over 2011–2026. A million messages hold
**1.88 GB of text**. The same messages, folded the same way, go to both
engines. Generating and folding alone takes about 40 s per million.

Run on the maintainer's laptop, cores 0–3 only (`taskset -c 0-3`), nice
15, in a scope capped at 8 GB; the page cache was warm (no root to drop
it), so "first" is a first query in the process, not a cold disk.

## Numbers, a million messages

| | SQLite FTS5 | tantivy 0.27 |
|---|---|---|
| Index on disk | 1,387 MB (FTS5's own tables 1,304 MB; 0.69 × the text) | 767 MB (0.41 × the text) |
| Indexing | 167 s, 6,000 messages/s (one thread) + 16 s `optimize` | 70 s, 14,300 messages/s (4 threads) |
| Peak memory while indexing | 229 MB (200 MB page cache asked) | 464 MB (1 GB writer budget) |
| One common word, `facture` (156,000 hits) | p50 78 ms, p95 82 ms | p50 1.3 ms, p95 1.3 ms |
| One rare word (189 hits) | 0.1 ms | < 0.1 ms |
| Prefix, `fact*` | p50 82 ms | p50 2.0 ms |
| Phrase, `"revue de sprint"` (≈ 1,000 hits) | p50 32 ms | p50 2.7 ms |
| `from:lenoir before:2024 devis` | p50 5.3 ms | p50 0.6 ms |

Every query returns the hit count and the 50 newest hits, as the
mockup's result list does. FTS5's cost grows with the number of hits
(it sorts them all by date); a mail store of the size the mockup shows
(48,000 conversations, say 150,000 messages) divides the worst case by
about seven. At 50,000 messages the common word took 3 ms.

Indexing speed does not matter for the product: the first copy is bound
by Gmail's download limit (about 2.5 GB a day), not by 6,000 messages a
second.

The phrase counts differ by four (1,027 against 1,023): FTS5 matched the
phrase in every column, tantivy in the subject and body only. Not a
difference of the engines.

## French (CONT-52)

The test sentence stored in NFD, "Réunion à l’été chez Œuvre & Cie,
jusqu’à lundi":

| query | FTS5 + our folding | tantivy + our folding | FTS5 alone on NFD |
|---|---|---|---|
| `ete` | found | found | found |
| `été` | found | found | found |
| `oeuvre` | found | found | **not found** |
| `œuvre` | found | found | found |
| `reunion` | found | found | found |
| `l'été` | found | found | found |
| `l’été` | found | found | found |
| `lundi` | found | found | found |
| `a` | found, no error | found, no error | found, no error |

This answers decision 0004's open question: FTS5's `unicode61` with
`remove_diacritics 2` does fold the combining marks of NFD text by itself.
Our folding step is still needed for ligatures (œ, æ) and is what makes
tantivy correct (its tokenizer splits NFD letters, CONT-52).

## What this changes in decision 0004

- FTS5 confirmed, with the measured margin; tantivy is the fallback for
  search-as-you-type or ranking.
- The folding step (`spikes/store/src/text.rs`) is part of the store:
  applied to everything indexed and to every query.
- A contentless FTS5 table (`content=''`, `contentless_delete=1`) is
  enough: the text is in the raw files, the index holds no copy.

## Not measured

- A cold disk (dropping the page cache needs root).
- Real mail: the synthetic corpus has realistic sizes and word
  frequencies, not real mail's quoted replies and signatures, which make
  more repetition and so a relatively smaller index.
- A prefix index (`prefix='2 3'`), which would speed up `fact*` at the
  cost of size; not needed at these numbers.
