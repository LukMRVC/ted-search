# Pivot table (LAESA-style) candidate source

Crate `lib/ted-idx-pivot`, CLI `--source pivot`. Diagnostics binary
`target/release/pivot-stats <dataset_dir> [ted|sed] [m] [buckets] [cap]`.

## 1. Structure

Pivots `p_1..p_m` (per size bucket, see 4.) and, for every collection tree `T`,
one byte per pivot

    s_i(T) = min(d(T, p_i), C)        C = --pivot-cap (1..=255, default 255)

stored row-major in collection order (`m` bytes per tree, the row number is the
tree id). The collection is size sorted, so the size window
`[|Q|-k, |Q|+k]` the engine computes is a contiguous row range. Rows are
grouped into blocks of 256 rows (blocks never straddle a bucket); each block
has a per-pivot min and max byte (zone map).

`d` (`--pivot-metric`) is

* `ted`: exact unit-cost TED, computed with `ted_verify::ted_k(a, b, C)`;
* `sed` (default): `delta(a,b) = max(SED(pre_a, pre_b), SED(post_a, post_b))`,
  plain unit-cost string edit distance on the label sequences of the preorder
  and postorder traversals (own banded implementation, `sed_capped`).

Query (`CandidateSource`, counted as candidate time):

1. for every bucket overlapping the window compute `q_i = d(Q, p_i)` with
   query-side cap `C + k` (value `C+k+1` means "more than `C+k`");
2. turn every `q_i` into an admissible byte range `[lo_i, hi_i]` (section 2);
3. for every block of the window: skip it if for some `i` the block's
   `[min_i, max_i]` misses `[lo_i, hi_i]`; otherwise test each row with the
   branch-free `(s_i - lo_i) mod 256 <= hi_i - lo_i` for all `i` and emit the
   survivors (ascending ids).

Accept (`--pivot-accept`, TED only): a `PairFilter` placed BEFORE the
lower-bound filter. It answers `Accept` if for some pivot of the tree's bucket
both distances are known exactly and `q_i + s_i <= k`, otherwise `Verify`
(never `Reject`). It shares the per-query pivot distances with the source
(`Rc<PivotIndex>` holding a per-query cache keyed by query id, k and the query
tree's address; if the source did not compute them, the filter computes them
lazily, so it is correct on its own too).

Chain with the CLI: `pivot source -> [pivot-accept] -> sed-struct -> verify`.

## 2. Soundness

**Metric.** Unit-cost TED is a metric. `SED` is a metric on strings, hence
`T -> SED(pre(T), pre(.))` is a pseudo-metric on trees (the traversal map is
not injective; pseudo is enough for the triangle inequality); the max of two
pseudo-metrics is a pseudo-metric. `delta <= TED` because one tree edit
operation changes each traversal string by one string edit (Guha et al.).
Then for any pivot `p`:

    TED(Q,T) >= delta(Q,T) >= |delta(Q,p) - delta(T,p)|        (reject)
    TED(Q,T) <= TED(Q,p) + TED(p,T)                            (accept, TED only)

`delta` gives no accept: `delta(Q,p) + delta(p,T)` bounds `delta(Q,T)`, not TED.
`sed-struct` must NOT be used as the table distance: its structural
tolerance depends on the remaining budget and is not transitive, so it does
not satisfy the triangle inequality.

**Capped values as intervals.** A stored byte `s < C` means `d(T,p) = s`;
`s = C` means `d(T,p) in [C, inf)`. The query value `q <= C+k` is exact,
`q = C+k+1` means `d(Q,p) in [C+k+1, inf)`. For intervals `A` (query) and `B`
(tree), `|a - b| >= max(0, lo_A - hi_B, lo_B - hi_A)`; reject iff this exceeds
`k` for some pivot. Solving for `s` gives the admissible range used by the scan:

    lo = min(max(q - k, 0), C)
    hi = q + k   (q exact)      or   255 (q capped)          (bytes, s <= C <= 255)

Check of the cases:
* `q` exact, `s < C`: admissible iff `q-k <= s <= q+k` (plain LAESA).
* `q` exact, `s = C`: `d(T,p) >= C`, so the only lower bound is `C - q`; keep iff
  `C <= q + k`. The upper side cannot reject (`d(T,p)` may be arbitrarily
  large, it can always be close to `q`) — hence `lo` is clamped to `C`: a naive
  `lo = q - k` would wrongly reject `s = C` when `q - k > C`. (The randomized
  test catches exactly this mutation.)
* `q` capped (`> C+k`): `s < C` gives `d(Q,T) >= C+k+1-s > k`: reject; `s = C`:
  both far from `p`, no information: keep. With `lo = min(C+1, C) = C`,
  `hi = 255` this is what the formula does.

Using `C + k` as query cap is sufficient: any larger query value would also
reject every `s < C` and keep `s = C`.

Accept requires `s < C` (exact), `q <= C+k` (exact) and `q + s <= k`.

**Buckets.** With `--pivot-buckets B` the collection is cut into `B`
contiguous row ranges (= size ranges) with their own pivots, chosen among the
bucket's trees. A row stores the distances to its own bucket's pivots and is
only ever tested against those, with `d(Q, p)` computed for exactly those
pivots, so every test is the same triangle inequality as above: sound for any
bucket assignment. Cost: the query computes `m` distances per bucket the
window touches.

**Pivot selection is irrelevant for soundness** (any tree is a valid pivot).

**Tests** (`lib/ted-idx-pivot/tests/soundness.rs`): random trees with 2–3
labels, 120 trees, 30 queries with `k in 0..9`, caps 2, 4, 7, 255, 1–4
buckets, random `m` and block size, both metrics, 48 configurations each:
(a) every stored byte equals `min(d, C)` with `d` recomputed independently;
(b) the source's output contains every true result (brute-force `ted_k` over
the whole collection); (c) every pair the accept filter accepts is a true
result; (d) the full chain (pivot source, accept, sed-struct, verify) equals
the plain engine. The tests assert that pruning and accepting actually happen
(not vacuous: 7091 window rows pruned and 10364 accepts in the TED test). Two
deliberate mutations (dropping the `min(.., C)` clamp of `lo`; accepting at
`q+s <= k+1`) make the tests fail. `sed_capped` is checked against a full DP
for all caps 0..13. Dataset-level identity: see section 5.

## 3. Page layout (8 kB pages)

The table is already a page-oriented, fixed-width heap:

* **Row** = `m` bytes (16 by default), no header needed because the row
  number is the tree id (tree ids are positions in the size-sorted
  collection). A page with a 24-byte header holds `floor(8168 / m)` rows:
  510 rows for `m = 16`, 255 for `m = 32`. Nothing is variable length; no
  overflow pages.
* **Zone map** per page (or per 256-row block, which is what is implemented):
  `m` minima + `m` maxima = `2m` bytes; for 510-row pages this is 32 bytes
  per page, either in the page header or in a separate small summary relation
  (one entry per page, scanned first). A block is skipped when for some pivot
  its `[min, max]` misses the query's `[lo, hi]`.
* **Size window -> page range**: the size-sorted order makes the window a
  contiguous range of pages, found from a tiny size->first-row directory (or a
  B-tree on size). Buckets are whole pages/blocks and carry their pivot ids in
  a bucket directory; pivot trees themselves are normal collection rows.
* **Alternative PAX layout**: inside one page store the `m` byte columns one
  after another (`510` bytes per pivot); the scan then becomes `m` passes of
  byte compares over contiguous columns (ideal for SIMD) ANDed into a 510-bit
  mask. Same space, same zone maps.
* **Ordering inside a size class** (not implemented): the zone maps only skip
  blocks if rows with similar pivot coordinates are adjacent. Reordering rows
  inside one size class (e.g. along a Z-order / Hilbert curve over the first
  few pivot coordinates) keeps the size-sorted invariant (window = contiguous
  rows), but the engine identifies trees by position, so a permutation needs
  an indirection array `row -> tree id` (4 bytes per row, or a tree-id column
  in the row). We measured that block skipping is ~0 with the plain size
  order (section 5) — because the window rows inside a size class are as
  mixed as the whole collection — so this is the obvious next step if the
  scan ever matters. It does not today: the scan costs well under 0.1 ms per
  query; the candidate time is dominated by computing `d(Q, p_i)`.

## 4. Pivot selection

Per bucket (build time, rayon-parallel):

1. sample `sample_pairs` (1000) pairs `(a, b)`: `a` uniform in the bucket,
   `b` uniform in the size window of `a` for `k = select_k` (the CLI uses the
   median `k` of the query file: the workload's typical threshold);
2. `candidates` (48) random trees of the bucket; compute their capped
   distances to all sampled trees;
3. greedy: repeatedly add the candidate that maximises the number of sampled
   pairs whose pivot lower bound (capped-interval rule) exceeds `select_k`,
   tie-break by the sum of `min(lb, k+1)`.

The reported "sampled window pairs pruned" is this objective at the end.

## 5. Measured results

All runs: release build, 100 queries per dataset, chain
`pivot source -> [pivot-accept] -> sed-struct (rev-preorder, preorder) -> verify`,
`m = 16`, block 256 rows. Every run below returned a result file **byte-identical**
to the foundation's `sed-struct --verify` reference produced from this worktree
before any change (sentiment, ptb, rna, dblp, python, treefam). swissprot was
not run (memory/time).

### Counters (sums over 100 queries)

Baseline (window source, sed-struct): verified = sed-struct survivors.

| dataset | config | window | candidates | pruned by pivots | accepted | verified | results | build |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| sentiment | baseline | 883664 | 883664 | - | 0 | 29109 | 10990 | - |
| sentiment | sed, 1 bucket | 883664 | 869835 | 1.6% | 0 | 29109 | 10990 | 0.7 s |
| sentiment | sed, 8 buckets | 883664 | 866954 | 1.9% | 0 | 29109 | 10990 | 4.9 s |
| sentiment | ted+accept, 1 bucket | 883664 | 863303 | 2.3% | 35 | 29041 | 10990 | 29 s |
| ptb | baseline | 355462 | 355462 | - | 0 | 16071 | 6903 | - |
| ptb | sed, 1 bucket | 355462 | 353655 | 0.5% | 0 | 16071 | 6903 | 6.4 s |
| ptb | ted+accept, 1 bucket | 355462 | 351595 | 1.1% | 57 | 15932 | 6903 | 73 s |
| rna | baseline | 121691 | 121691 | - | 0 | 27536 | 27525 | - |
| rna | sed, 1 bucket | 121691 | 88992 | 26.9% | 0 | 27536 | 27525 | 32 s |
| rna | sed, 8 buckets | 121691 | 63949 | 47.4% | 0 | 27536 | 27525 | 145 s |
| rna | ted C=32 +accept, 1 bucket | 121691 | 98067 | 19.4% | 551 | 26984 | 27525 | 22 s |
| rna | ted C=32 +accept, 8 buckets | 121691 | 62424 | 48.7% | 6893 | 20643 | 27525 | 379 s |
| dblp | baseline | 14671217 | 14671217 | - | 0 | 134790 | 134598 | - |
| dblp | sed, 1 bucket | 14671217 | 14225550 | 3.0% | 0 | 134790 | 134598 | 6.3 s |
| dblp | sed, 8 buckets | 14671217 | 14482540 | 1.3% | 0 | 134790 | 134598 | 13 s |
| dblp | sed, 32 buckets | 14671217 | 14346983 | 2.2% | 0 | 134790 | 134598 | 7.0 s |
| dblp | ted+accept, 8 buckets | 14671217 | 14359896 | 2.1% | 140 | 134650 | 134598 | 126 s |
| python | baseline | 343544 | 343544 | - | 0 | 140317 | 140317 | - |
| python | sed, 1 bucket | 343544 | 258960 | 24.6% | 0 | 140317 | 140317 | 42 s |
| python | sed, 16 buckets | 343544 | 257859 | 24.9% | 0 | 140317 | 140317 | 245 s |
| treefam | baseline | 50781 | 50781 | - | 0 | 6198 | 6182 | - |
| treefam | sed, 1 bucket | 50781 | 49380 | 2.8% | 0 | 6198 | 6182 | 4.6 s |
| treefam | sed, 8 buckets | 50781 | 39416 | 22.4% | 0 | 6198 | 6182 | 33 s |

**The pivot table never removes a pair that sed-struct would have let
through**: `verified` (without accepts) is identical to the baseline in every
configuration. Every pair rejected by the triangle inequality is also rejected
by sed-struct. The only reduction of verification work comes from the TED
accept rule, which is significant only on rna with per-bucket pivots (6893 of
27525 results accepted, 25%); elsewhere it accepts 35–551 pairs.

### Distance distributions (`pivot-stats`, sed metric, 16 global pivots)

`d(T,p)` = all stored table bytes; "IQR in window" = per-pivot interquartile
range of `d(T,p)` over the size window of the median-size tree (median over
the 16 pivots); pairs = 2000 random pairs (a, b in a's size window, median k).

| dataset | k (median) | d(T,p) p10 / p50 / p90 (capped) | IQR in window | pair delta p10 / p50 / p90 | pair TED p10 / p50 / p90 | pairs with TED <= k |
|---|---:|---|---:|---|---|---:|
| sentiment | 30 | 18 / 34 / 58 (0%) | 16 | 19 / 35 / 53 | 21 / 40 / 65 | 27.4% |
| ptb | 58 | 50 / 76 / 121 (0.1%) | 13 | 40 / 68 / 103 | 43 / 74 / 117 | 26.5% |
| rna | 5 | 21 / 115 / 255 (13%) | 5 | 9 / 42 / 73 | 9 / 46 / 84 | 2.1% |
| dblp | 11 | 13 / 18 / 26 (0%) | 5 | 14 / 18 / 23 | 14 / 19 / 24 | 1.2% |
| python | 4 | 138 / 255 / 255 (59%) | 0 | 18 / 254 / >255 | 6 / 136 / >255 | 5.6% |
| treefam | 59 | 254 / 255 / 255 (90%) | 0 | 73 / >255 / >255 | 50 / 98 / 175 (n=456) | 19.1% |

Reading: a pivot can only separate `Q` and `T` if `|d(Q,p) - d(T,p)| > k`;
inside one size window the spread of `d(T,p)` (IQR) is **smaller than k** on
sentiment (16 vs 30), ptb (13 vs 58) and dblp (5 vs 11): distances are
concentrated, as feared, and no choice of pivots can help (the greedy
selection reaches only 3–10% of sampled within-window pairs). On rna (k = 5)
the spread is about k and the queries sit in dense clusters, so a quarter to
a half of the window is pruned. On python and treefam the trees are so large
that most stored distances hit the u8 cap (59% / 90%); only trees close to
some pivot carry information, which is why per-size-bucket pivots help on
treefam (2.8% -> 22.4%). A u16 table (C up to 65535) would remove the cap
effect there at twice the space; not implemented.

Global vs per-bucket pivots: buckets helped where the table is cap-limited
(treefam) or the selection can specialise to a narrow size range (rna,
27% -> 47%); they did nothing on sentiment, ptb, python and were slightly worse
on dblp (8 buckets: 1.3% vs 3.0% global; dblp sizes are so narrow that every
window spans all buckets, so each bucket's pivots are fitted on fewer pairs).
They multiply build time (selection per bucket) and the per-query pivot cost
(`m` distances per touched bucket).

Block skipping (zone maps) in size order: 0% (sentiment, ptb, treefam), 0.6%
(rna), 0.8% (dblp), 26.5% (python). Rows of one size class are unordered with
respect to the pivot coordinates; see the reordering note in section 3.

### Time (noisy)

The machine was shared by 5–6 concurrent builds/benchmarks during all runs,
so the timings vary by up to 2x between identical runs (e.g. the
sentiment baseline took 7.9 s in baseline-01, 10.9 s in our reference run
and 6.7–7.8 s in four further window-source runs of the same pipeline). Within that noise we see **no query-time gain**:

* the scan itself is cheap (dblp, 14.7 M window rows: ~140 ms candidate time
  for 100 queries, i.e. ~10 ns/row including the pivot distances); the
  saved sed-struct calls on pruned rows are 3% of the window on dblp and
  sentiment, so the filter phase does not measurably shrink;
* on rna and python, where 25–49% of the window is pruned, the whole
  filter phase was already small (rna ~28 ms, python ~124 ms per 100
  queries in the reference run) next to verification;
* the TED pivot metric costs query-time pivot distances: ptb 1.6 s of
  candidate time for 100 queries (16 TED calls of size ~70 with cap 255+k),
  rna 35–48 ms;
* on rna, 8-bucket TED accept avoids 6893 of 27536 TED runs, but rna TEDs are
  cheap (~5 us each), so the saving (~35 ms in total) is within noise.

## 6. When it helps / does not help

* Does not help when the within-window distance spread is below `k`
  (sentiment, ptb, dblp): pruning < 3%, nothing that sed-struct does not
  already reject, no accepts worth mentioning. This is the expected
  concentration-of-distances effect and it is measured, not assumed.
* Helps as a cheap pre-filter where `k` is small relative to the spread
  (rna, python: 25–49% of the window dropped at ~10 ns/row instead of one
  sed-struct call per row). With today's sed-struct this saves little,
  because sed-struct is itself fast and already exact on these datasets, but
  it would matter in a disk-based setting: the 16-byte rows of the pruned
  trees never need to be fetched, and with a within-size-class reordering
  whole pages could be skipped.
* Accept (exact TED metric) only pays off when queries fall into dense
  clusters around pivots with small k (rna with per-bucket pivots: 25% of
  results accepted). It needs an exact-TED table, whose build is expensive
  for large trees: we did not build TED tables for python and treefam
  (sed-metric builds already take 42–245 s; extrapolating from rna, where the
  TED table with C = 32 took 22 s for 145-node trees vs 32 s for SED with
  C = 255, and from ptb (TED C=255: 73 s vs SED 6 s for 71-node trees), a
  C = 255 TED table on treefam (2636-node trees, ted_k cost growing with
  both size and cap) would take hours).
* u8 caps make the table useless for large trees with C = 255 (treefam:
  90% capped). Use per-size-bucket pivots or a u16 table there.
