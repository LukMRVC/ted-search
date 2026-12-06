# Label posting lists with structural vectors (`--source postings`)

Crate `lib/ted-idx-postings`, a `CandidateSource` for the search engine. It is
the structural filter of Hütter, Pawlik, Löschinger, Augsten (ICDE 2019,
"Effective Filters and Linear Time Verification for Tree Similarity Joins")
turned into an inverted index: instead of running the per-pair lower bound
(`lib/ted-lb-structural`) over every tree of the size window, it reads, per
label, the entries of the trees that could still match.

## Structure

For a node `v` of a tree with `n` nodes let

    vec(v) = (left, ancestors, following, descendants)

be the numbers of nodes to the left of `v` (before it in preorder and not an
ancestor), its ancestors, the nodes following it (after the subtree in preorder)
and its descendants. They sum to `n-1`. In preorder (index `p`, depth `d`,
subtree size `s`): `left = p-d`, `ancestors = d`, `following = n-p-s`,
`descendants = s-1`.

The index has one posting list per label. An entry is `(tree id, vec)`;
a list is sorted by tree id (several entries per tree if the label repeats,
in preorder). Tree ids are positions in the size-sorted collection, so the size
window `[|Q|-k, |Q|+k]` is a contiguous id range `[lo, hi)` of the collection
and, in every list, a contiguous slice found by two binary searches on the ids.

Components are stored as `u16` with saturation (`min(x, 65535)`); see "Soundness"
for why saturating is safe. In memory an entry is 12 bytes (4 id + 4x2 vec).

## Query `(Q, k)`

1. `|Q| <= k`: fallback, every tree of the window is a candidate (counted).
2. Compute `vec` of all query nodes. For every query node find the length of its
   label's list slice inside the window (0 if the label does not occur in the
   collection).
3. Choose `P` probe nodes, the ones with the SHORTEST slices (ties by preorder).
   `P` = `k+1` (`kplus1`), `min(|Q|, 2k+2)` (`2k`) or `|Q|` (`all`). Several
   probe nodes may share a label; they are distinct probes (not distinct labels).
4. A probe `u` is *satisfied* in tree `T` if `T` has a node `w` with `label(w) =
   label(u)` and `L1(vec(u), vec(w)) <= k`. Count satisfied probes per tree; the
   threshold is `P-k`. Trees reaching it are the candidates (ascending ids).
   * `kplus1`: threshold 1; scan the `k+1` slices once (one scan per distinct
     label, all probes of that label tested per entry), count each probe once
     per tree.
   * `2k`, `all` (default evaluation, "hybrid"): scan only the `k+1` shortest
     probes with threshold 1, then complete the count of every survivor by one
     binary-search lookup per remaining probe (with early exit when the
     threshold is reached or can no longer be reached). Identical candidates to
     scanning all `P` slices (`--posting-scan`), but the long lists of frequent
     labels are never read sequentially.

## Soundness argument

Claim: if `TED(Q,T) <= k` (unit costs), then for every set of `P` distinct query
nodes at least `P-k` of them are satisfied in `T`.

* Let `M` be an optimal mapping, `cost(M) = del + ins + rel <= k` (`del` query
  nodes unmapped, `ins` tree nodes unmapped, `rel` mapped pairs with different
  labels).
* Region lemma: if `M` maps `v -> w`, then `L1(vec(v), vec(w)) <= del + ins`.
  A TED mapping preserves ancestor and left-to-right relations, so nodes of
  `left(v)` / `ancestors(v)` / `following(v)` / `descendants(v)` that are mapped
  go to the same region of `w`. In one region `R`: if `|R_v| > |R_w|` then at
  least `|R_v|-|R_w|` nodes of `R_v` are unmapped (deleted), else at least
  `|R_w|-|R_v|` nodes of `R_w` are inserted. The four regions of `v` are disjoint
  parts of `Q`, those of `w` of `T`, so summing the four absolute differences
  gives at most `del + ins <= k`.
* Counting: `|Q| = del + (mapped pairs)` and `mapped = rel + equal`, so
  `equal = |Q| - del - rel >= |Q| - k` (using `ins >= 0`). Each query node in an
  equal-label pair is satisfied by its partner (same label, `L1 <= k`). The
  partners need not be distinct for this necessary condition. So at least
  `|Q|-k` query nodes are satisfied, at most `k` are not; among any `P` distinct
  query nodes at most `k` are unsatisfied, i.e. at least `P-k` are satisfied.
  `P >= k+1` makes the threshold `>= 1`.
* Hybrid evaluation: a tree with `>= P-k >= 1` satisfied probes among `P`
  satisfies at least one of any `k+1` of them (otherwise `k+1` would be
  unsatisfied, leaving at most `P-k-1`). So the `k+1`-probe survivors are a
  superset, and the lookups only complete the exact count.
* Assumptions needed: (i) tree id order equals non-decreasing size order and the
  window passed in is the engine's `[|Q|-k, |Q|+k]` window (any superset of it
  would be fine too, only a subset would not); (ii) the satisfied test uses the
  *query's* `k` and nothing derived from the data tree's size; (iii) the count is
  over distinct probe NODES, each counted at most once per tree (a probe that
  matches two nodes of `T` counts once; two probes with the same label count
  twice if both are satisfied).
* Saturation: `|min(a,c) - min(b,c)| <= |a-b|`, so L1 of saturated vectors is
  never larger than the true L1 and no satisfied test turns false.
* Holes found in the idea as given: none in the soundness. Note the argument is
  an upper bound on how much the index can prune, not a guarantee: the structural
  filter is weak when `k` is close to `n` (every vector is within `k` of almost
  everything) or when few labels exist.

## Tests

`lib/ted-idx-postings/tests/soundness.rs`:

* `edited_trees_are_candidates`: 2500 random cases; query tree `Q` with 1-18
  nodes over 2-4 labels, `k` from 0 up to `|Q|+5`, a tree `T` made from `Q` by
  `<= k` random unit edit operations (relabel, insert a node adopting a run of
  children, delete a node splicing its children, delete a single-child root),
  hidden in a random collection. For all three probe modes, hybrid and full
  scan: `T` is returned, ids are inside the window, ascending, duplicate free,
  and hybrid == scan.
* `candidates_contain_all_true_results`: 40 random collections of 60 trees, 15
  queries each, `k` in 0..8: the candidate set (all modes, both evaluations)
  contains every tree with `ted_k <= k`, and the engine with the source returns
  exactly the brute-force result.
* `vectors_match_naive`: region vectors against a quadratic recomputation.
* Mutation check (done by hand): making the vector test `L1 <= k-1`, or
  requiring `P-k+1` probes, or the hybrid early exit `sat+remaining <= thr`,
  makes the first two tests fail.
* Dataset level: result files with `--source postings` are byte-identical to the
  `sed-struct --verify` reference on sentiment, ptb, rna, dblp, python, treefam
  (all probe modes, hybrid and scan; see the table).

## Page layout (8 kB pages, GIN-like)

* Entry tree (B-tree on `label id`): key = label id (4 B, the dictionary id
  the trees already use), value = pointer to the label's posting tree plus
  `(entry count, min tree id, max tree id)`, about 20 B per key, so ~350 keys per
  8 kB page (2-3 levels even for the 1.4M labels of python, which are mostly
  rare: a label occurring in a handful of trees has a posting list of a few
  entries). Short lists (up to ~100 B compressed) are stored *inline* in the
  entry-tree leaf instead of a pointer; that covers the bulk of the labels in
  dblp/python/treefam (see "labels" vs "entries" in the table: ~3-30 entries/label).
* Posting list/tree of a label: ordered by `(tree size, tree id)`, which is
  tree id order since ids are size ranks. Leaf pages hold compressed segments:
  per tree run `delta(tree id)` as varint + run length (1 B), then per entry the
  four vec components as varints (`left`, `ancestors`, `following`,
  `descendants`; values mostly < 128, so 1 byte each). The estimate over the
  datasets is in the results table ("paged est."), roughly 5-7 B/entry instead of
  12 B in memory.
* Skip by size: every posting-tree leaf page records its first tree id (and with
  it the first tree size, since ids are size ranks), and inner pages keep the
  separator ids, so the window start is found by descending `log_fanout(pages)`
  pages and the scan stops at the first id `>= hi`. Segments inside a page carry
  a small header (first id, entry count, byte length) allowing skips by size
  without decoding.
* Fixed-width: the entry-tree key and value, the segment headers, the id deltas'
  width class. Variable: the varint payload of a segment. Overflow: lists larger
  than one page become a posting tree (a B-tree over segments keyed by first tree
  id); there is no overflow of single entries (an entry is at most 4+8 bytes
  even for 100k-node trees if u16 saturation is used, <= 20 B with varints).
* Query access pattern: the hybrid evaluation does `k+1` range scans (sequential
  pages) and, per surviving tree and remaining probe, one point lookup in a
  posting tree (`log` pages, typically cached: the tree entry pages near the
  root). With `scan_all` every probe is a range scan.

## Results

All numbers: 100 queries per dataset, `sed-struct` filter and exact verification
behind the source, single thread, `--source postings`. swissprot was skipped
(1.2 GB; the index would need ~1.3 GB of memory at 12 B/entry for ~107M entries).
Result files of EVERY run below (36 runs: 6 datasets x {baseline, kplus1, 2k,
all, 2k-scan, all-scan}) are identical to the foundation's `sed-struct --verify`
results (`cmp`).

Counters, sum over the queries (`window` = trees in the size window = candidates
of the default source; `verified` is the same with and without the source in all
cases, because sed-struct is exactly as strong as the index condition plus its
own ordering constraints):

| dataset | window | cand. kplus1 | cand. 2k | cand. all | rejected by sed-struct (base / kplus1 / all) | verified | results |
|---|---:|---:|---:|---:|---|---:|---:|
| sentiment | 883664 | 876839 | 845032 | 845032 | 854555 / 847730 / 815923 | 29109 | 10990 |
| ptb | 355462 | 355322 | 347810 | 347810 | 339391 / 339251 / 331739 | 16071 | 6903 |
| rna | 121691 | 116771 | 84843 | 83872 | 94155 / 89235 / 56336 | 27536 | 27525 |
| dblp | 14671217 | 1421504 | 788873 | 786658 | 14536427 / 1286714 / 651868 | 134790 | 134598 |
| python | 343544 | 140437 | 140317 | 140317 | 203227 / 120 / 0 | 140317 | 140317 |
| treefam | 50781 | 50587 | 42017 | 39800 | 44583 / 44389 / 33602 | 6198 | 6182 |

Posting work per query (mean over the 100 queries) and fallbacks. The
fallback (`|Q| <= k`) never happened (0/100 on every dataset). "scan" =
`--posting-scan` (all probes scanned). Lookups are binary searches of the
hybrid evaluation:

| dataset | entries scanned kplus1 / 2k hybrid | entries scanned 2k-scan / all-scan | lookups 2k / all (hybrid) |
|---|---:|---:|---:|
| sentiment | 144470 | 153024 / 153024 | 9825 / 9825 |
| ptb | 86344 | 131671 / 131671 | 6407 / 6407 |
| rna | 4177 | 11077 / 11813 | 4647 / 5151 |
| dblp | 17315 | 1654345 / 1654345 | 108859 / 114755 |
| python | 2054 | 14857 / 142499 | 6363 / 62527 |
| treefam | 13101 | 49905 / 71230 | 19874 / 42627 |

(Entries scanned per query exceed the window size of sentiment/ptb because a
label list holds several entries per tree.)

Index size and build (single-threaded build of the lists, not in query time):

| dataset | labels | entries | memory (12 B/entry) | paged estimate | build |
|---|---:|---:|---:|---:|---:|
| sentiment | 19467 | 350688 | 4.2 MB | 1.8 MB | 30 ms |
| ptb | 12965 | 274353 | 3.3 MB | 1.5 MB | 21-31 ms |
| rna | 169 | 2443856 | 29.3 MB | 12.3 MB | 110-120 ms |
| dblp | 992864 | 3910948 | 46.9 MB | 25.2 MB | 720-770 ms |
| python | 1434038 | 45483666 | 545.8 MB | 278.8 MB | 4-6 s |
| treefam | 1276005 | 13328065 | 159.9 MB | 86.3 MB | 1.3-2.4 s |

Query-phase time in ms, sum over 100 queries, candidate source + sed-struct
filter (`candidates_us + filter_us`), one run per cell, taken while 4-6 other
builds/benchmarks were running on the 4 shared cores. Treat differences below
~30% as noise (e.g. the same configuration varied by +-20% between runs):

| dataset | window only | kplus1 | 2k | all | 2k-scan |
|---|---:|---:|---:|---:|---:|
| sentiment | 3465 | 3757 | 3554 | 4528 | 4219 |
| ptb | 3538 | 4306 | 4567 | 5077 | 4929 |
| rna | 45 | 32 | 51 | 62 | 34 |
| dblp | 10743 | 1541 | 1382 | 1428 | 1409 |
| python | 130 | 147 | 142 | 344 | 134 |
| treefam | 506 | 573 | 549 | 718 | 671 |

The verification phase is unchanged by construction (same verified pairs).

### Reading the numbers

* The prediction holds for dblp: with ~1M distinct labels (mostly rare ones,
  that is title/author strings) and `k = 11` the `k+1` shortest lists contain
  17k entries per query and shrink the 146k window trees per query to 14k
  candidates; the filter phase drops from 10.7 s to 1.5 s (7x). The `2k`
  evaluation halves the candidates again but costs as much in lookups
  (random binary searches, ~70 ns each including the scan) as it saves in sed-struct calls.
* python and rna: the index is far more selective than needed. In python, `2k`
  returns EXACTLY the verified set (candidates = verified = results = 140317,
  sed-struct rejects nothing). But sed-struct was already cheap there (130 ms of
  2.7 s total), the index (546 MB, 4-6 s build) therefore buys nothing in wall
  time; the filter phase is not the bottleneck, verification is, and the
  verification count is untouched. On rna the lists of 169 labels are long
  (2.4M entries; 4177 scanned per query for `kplus1`), the saved filter time is
  below the noise.
* sentiment and ptb (few effective labels relative to tree size and k ~ n/2..n):
  the window is nearly the whole collection and the probes prune only 1-5% of it
  (845k of 884k, 348k of 355k candidates for `all`); scanning costs about as much
  as the per-pair filter it replaces, so the end-to-end filter phase is
  equal-or-slower (3.5-5 s either way). Same conclusion as for the structural
  filter itself (1-3% precision there): confirmed, no gain. `all` equals the
  full structural bound computed through the index, and it still leaves 29109
  of 883664 pairs for sed-struct to cut to the verified set (sed-struct is
  stronger than the plain structural bound there).
* treefam (2.6k-node trees, `k = 57`): the structural vectors do not separate
  trees much (candidate share 99% / 83% / 78% for kplus1 / 2k / all), and
  the index costs 160 MB; not useful at this `k/n`.
* Probe-set trade-off: more probes = fewer candidates (dblp 1.42M -> 0.79M,
  rna 117k -> 84k, treefam 50.6k -> 39.8k), but strictly more posting work; in
  total time `kplus1` is the best or tied on every dataset except dblp and
  python, where `2k` is within noise. `kplus1` is the default.
* Why the hybrid evaluation exists: scanning all `2k+2` probe lists on dblp reads
  1.65M entries per query (a few probe nodes carry frequent labels); the hybrid
  reads 17k plus 109k lookups. Entries scanned drop 95x, the time barely changes
  (random lookups are not cheap). It does reduce sequential I/O in the page
  layout: lookups hit upper posting-tree pages that stay cached.
* Memory: the index costs 12 B per node of the collection; swissprot is out of reach in this in-memory form.

## When it helps

Helps: many labels, mostly rare (dblp, python), small `k` relative to the size,
large collection, filter phase dominant (dblp: 10.7 s of ~14 s). Does not help:
few distinct effective labels or `k` close to `n` (sentiment, ptb), large trees
with large `k` (treefam), datasets where verification dominates and sed-struct
is cheap (python, rna). The candidate set is never worse than the size window,
and the final results are exact (the index only removes pairs whose structural
lower bound exceeds `k`).
