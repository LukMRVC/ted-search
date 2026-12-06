# Upper-bound accept filter (`--ub-accept`)

On rna, dblp, python and treefam the `sed-struct` lower bound is ~100 % precise:
almost every pair it lets through IS a result, so nearly all remaining query
time is exact TED on pairs whose answer is already "yes". This filter proves
the "yes" directly: it turns the string alignment that the `sed-struct` DP
computes anyway into an explicit tree edit mapping. A mapping of cost `<= k`
is a certificate for `TED <= k`, so the pair is accepted without running TED.

Code: `lib/ted-lb-sed-struct/src/align.rs` (frontier-recording DP + traceback),
`lib/ted-ub-sed` (mapping, upper bound), `lib/ted-search/src/ub_accept.rs`
(engine filter `SedStructUbFilter`), CLI flag `--ub-accept`.

## Algorithm

For one pair (Q, T) that survived the lower bound (value `lb <= k`):

1. **Alignment.** `align::frontier_distance` runs the same Berghel-Roach /
   Ukkonen recurrence as `bounded_string_edit_distance_with_structure` (same
   band, same budget pruning, same rule "no substitution where the structural
   test failed", tolerance = remaining budget) but keeps the frontier row of
   every edit level - at most `(k+2) x (2k+3)` cells. `align::traceback` walks
   it back from the end cell and emits the aligned position pairs P (matches
   and substitutions). P is strictly increasing in both strings.
2. **Complementary ranks.** A traversal string is in (reversed) preorder or
   (reversed) postorder. For each string position `other_ranks` computes the
   node's rank in the OTHER order, from the structural coordinates already in
   the string, in one linear pass with a stack (e.g. preorder string:
   `desc = (sum+diff)/2`, depth = number of open subtrees,
   `post = pre + desc - depth`). Nothing extra is stored per tree.
   The four kinds are: `preorder`; `reversed-postorder` = preorder read
   backwards; `postorder`; `reversed-preorder` = postorder read backwards. The
   benchmark pair `reversed-preorder` + `preorder` is therefore one
   postorder-type and one preorder-type alignment.
3. **Heaviest tree-consistent subset.** Sort P by the complementary rank on the
   Q side (a scatter, the ranks are a permutation) and take the maximum-weight
   subsequence that is strictly increasing in the complementary rank on the T
   side: weight 2 for equal labels, 1 for a relabel pair; Fenwick prefix-max,
   `O(|P| log n)`. If P is already increasing (the common case on the precise
   datasets) this is detected in the same linear scan and the Fenwick tree is
   skipped.
4. **Greedy augmentation** (only if the cost is still `> k`). Unmapped Q nodes
   are visited in string order; an unmapped T node `w` may be paired with `v`
   iff `w` lies strictly between the images of `v`'s nearest mapped neighbours
   in string order AND in the complementary order. First pass: equal labels
   only (+2), second pass: any pair (+1). Work is capped at `64(|Q|+|T|)` steps.
5. `UB = |Q| + |T| - weight`. `UB <= k` -> `Accept`, else next attempt / `Verify`.

Attempts (`UbStrategy`, default): tolerance `lb` first, then `k`; at each
tolerance the first traversal, then the second; stop at the first `UB <= k`.
The tolerance is the DP's `k` parameter: with a smaller value fewer
structurally implausible pairs may be aligned, so the alignment is more often a
tree mapping. If `TED = d`, the strings are within distance `d` at tolerance
`d` (that is exactly the lower-bound property), so starting at `lb` loses
nothing. (A tolerance `t` at which the strings are further apart than `t`
proves `TED > t`; this raised lower bound is reported by the library but not
used for any decision.)

## Soundness

Claim: every accepted pair has `TED <= k`.

*Mapping characterisation.* For two distinct nodes of an ordered tree, `v` is
an ancestor of `v'` iff `pre(v) < pre(v')` and `post(v) > post(v')`; `v` is to
the left of `v'` iff `pre(v) < pre(v')` and `post(v) < post(v')`. So the
relation between two nodes is determined by the two signs
`sgn(pre(v)-pre(v'))`, `sgn(post(v)-post(v'))`. A set M of node pairs is an
edit mapping (one-to-one, ancestor-preserving, sibling-order-preserving) iff
for any two pairs `(v,w)`, `(v',w')` both signs agree between Q and T, i.e. iff
M is a strictly increasing chain in preorder rank AND in postorder rank (strict
monotonicity also gives one-to-one). With unit costs
`cost(M) = (|Q|-|M|) + (|T|-|M|) + #relabels = |Q| + |T| - sum(weights)` and
`TED = min cost(M) <= cost(M)`.

*The mapping we build is such a chain.* (a) Pairs that are not strictly
increasing in string position are dropped before anything else
(`ChainScratch::best_chain` checks this itself, so nothing depends on the DP or
the traceback being right - any set of pairs is safe to feed in). String
position is preorder or postorder rank, possibly reversed in BOTH trees, which
preserves "same order". (b) The LIS keeps a subset that is strictly increasing
in the complementary rank. (c) Augmentation: M is a chain in each order, so a
new pair that lies strictly between its nearest neighbours in each order is
comparable in the right direction with every pair of M (transitivity); pairs
are added one at a time and the neighbour windows are recomputed from the
current M.

*Assumptions.* Unit costs. `LabelId` equality is label equality (query and
collection are parsed with the same dictionary). The traversal strings are the
real traversals and their `sum`/`diff` have the meaning used by
`ted-lb-sed-struct` - `other_ranks` is derived from that and would silently be
wrong if the encoding changed; the test `other_ranks_match_the_tree` pins it
for all four kinds. Reject decisions are untouched (the unchanged two-row DP).

*Was the idea as given correct?* Yes. Two details worth stating: the DP's
substitutions are always different-label pairs (weight 1), and its frontier
contains two kinds of non-path cells (a value carried over a level without an
edit when substitution is forbidden, and rows past the end of a string after a
"substitution" at the border); the traceback handles both, and because of (a)
neither can affect soundness. Also: calling
`bounded_string_edit_distance_with_structure` directly with a length difference
`> k` reads out of bounds (unchecked indexing); `sed_struct_k` never does that,
and `frontier_distance` returns `usize::MAX` for it.

*Tests.* `lib/ted-ub-sed/tests/soundness.rs`: an independent checker validates
every produced mapping with the textbook definition on preorder intervals read
from the parsed tree (one-to-one; `anc(v,v') == anc(w,w')`;
`left(v,v') == left(w,w')` for all pairs) and recomputes its cost from the
labels; `UB >= TED` against `ted_k(k = |T1|+|T2|)` on 4000 pairs (random trees
with 1-3 labels, and copies with 1-5 random delete/insert/relabel operations) x
4 traversal kinds x 6 tolerances, plain and augmented; 6000 pairs (rotating
over 3 traversal selections) x 8 thresholds x 5 strategies x 2 lower-bound
hints: an accept never happens with `TED > k`, and the lower bound never
rejects a result. `lib/ted-search/tests/ub_accept.rs`: engine results equal brute
force for the combined filter, the accept-only filter alone and after `lblint`.
`ub_eval` additionally asserts `UB >= TED` and "no accept of a non-result" on
every lower-bound survivor of the real datasets. A deliberately broken LIS
(treat every alignment as a chain) makes the tests fail.

## Reuse or recompute?

Both were measured. Recording the frontier for EVERY candidate (true single
pass) makes the first-traversal DP 13-50 % slower (sentiment 2.9-3.2 s ->
3.5-3.6 s, ptb 3.4-3.7 -> 4.2-4.3 s, dblp 8.9-9.2 s -> 11.1-11.3 s, treefam
0.36-0.38 -> 0.51-0.58 s, rna 20 -> 21-22 ms; back-to-back A/B/A/B in one
process, `ub_eval`; part of the gap is that the new function uses checked
indexing where the old one uses `get_unchecked`), while the whole upper-bound
stage run only on lower-bound survivors costs 0.01-1 s because survivors are
few (0.9 % of the window on dblp, 3-5 % on sentiment/ptb) or the DP is cheap
next to TED (treefam 12 %, rna 23 %, python 41 %). So the filter is two-phase: the unchanged two-row DP
decides Reject, and only survivors get the recording DP + traceback. What is
reused from the lower bound: the preprocessed strings (one shared index), the
DP recurrence itself, and the value `lb` as the first tolerance.

## 8 kB pages

The filter adds NO stored data. It reads what the `sed-struct` lower bound
reads: per tree a row keyed by `(size, tree_id)` (clustered, so the size window
is one range scan) with the two traversal strings, fixed-width 12 bytes per
node and traversal (`label i32, sum i32, diff i32`), 24 B/node. About 330 nodes
fit in one 8 kB page; larger trees need an overflow chain (python avg 943
nodes = 3 pages, treefam avg 2636 nodes = 8 pages). `sum` of a preorder-type
string is `n-1-i` and need not be stored (8 B/node); varint/delta coding of
`diff` would shrink it further. Everything else is per-query scratch in
memory: the frontier ((k+2)(2k+3) 8-byte cells, 54 kB at k = 57), 4 B/node of
ranks for the current pair, the Fenwick tree. In a database the accept has a
second benefit that the in-memory benchmark cannot show: an accepted pair never
touches the pages that hold the tree itself (needed only by exact TED).

## Results

100 queries per dataset, single thread, `--sed-traversal-first
reversed-preorder --sed-traversal-second preorder`. Result sets with
`--ub-accept` are byte-identical to plain `sed-struct --verify` on all six
datasets (`cmp` of the `query,tree` files).

Counters (deterministic). window = candidates and rejected are unchanged.

| dataset | window | rejected | results | verified before | accepted | verified after | results accepted |
|---|---:|---:|---:|---:|---:|---:|---:|
| sentiment | 883664 | 854555 | 10990 | 29109 | 6400 | 22709 | 58.2 % |
| ptb | 355462 | 339391 | 6903 | 16071 | 4042 | 12029 | 58.6 % |
| rna | 121691 | 94155 | 27525 | 27536 | 27498 | 38 | 99.9 % |
| dblp | 14671217 | 14536427 | 134598 | 134790 | 134598 | 192 | 100 % |
| python | 343544 | 203227 | 140317 | 140317 | 140317 | 0 | 100 % |
| treefam | 50781 | 44583 | 6182 | 6198 | 6171 | 27 | 99.8 % |

Wall time, ms, sum over the queries; A = without (two runs), B = with (three
runs), alternated. The machine was shared with other builds/benchmarks, so only the
large differences mean something.

| dataset | total A | total B | filter A | filter B | verify A | verify B |
|---|---:|---:|---:|---:|---:|---:|
| sentiment | 9001-9996 | 6992-7494 | 4539-4974 | 4218-4575 | 4461-5021 | 2772-2937 |
| ptb | 12582-14503 | 10792-10883 | 4016-4594 | 4651-4740 | 8565-9908 | 6074-6232 |
| rna | 181-324 | 43-77 | 31-41 | 43-77 | 151-282 | 0-1 |
| dblp | 11294-15109 | 8777-9401 | 9096-12100 | 8760-9381 | 2184-2995 | 5 |
| python | 2646-4154 | 214-257 | 138-225 | 214-257 | 2503-3924 | 0 |
| treefam | 8911-10641 | 553-747 | 524-619 | 518-697 | 8385-10020 | 34-48 |

Cost of the upper-bound part alone (all survivors, one process, `ub_eval`):
rna 12-13 ms, treefam 86-97 ms, python ~110 ms, dblp 220-350 ms, sentiment
590-600 ms, ptb 920-1030 ms.

What each ingredient contributes (true results accepted):

| dataset | first traversal @k | both @k | + tolerance `lb` first | + augmentation (default) |
|---|---:|---:|---:|---:|
| sentiment | 2.0 % | 25.6 % | 27.9 % | 58.2 % |
| ptb | 7.2 % | 18.0 % | 20.1 % | 58.6 % |
| rna | 89.0 % | 98.0 % | 98.0 % | 99.9 % |
| dblp | 83.5 % | 83.9 % | 83.9 % | 100 % |
| python | 100 % | 100 % | 100 % | 100 % |
| treefam | 85.6 % | 91.9 % | 91.9 % | 99.8 % |

More rungs on the tolerance ladder (`lb, 2lb+1, ..., k`) accepted exactly the
same pairs as `lb, k` on every dataset, so the default is two rungs.

Tightness, `UB - TED` over ALL true results (exact TED from the verifier).
"plain" = alignment at tolerance k + LIS, best of both traversals; "best" =
ladder + augmentation, best of both traversals.

| dataset | variant | 0 | 1 | 2 | 3 | 4 | 5-9 | >=10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| sentiment | plain | 1792 | 1654 | 2141 | 1769 | 1383 | 2206 | 45 |
| sentiment | best | 5019 | 3037 | 1673 | 757 | 309 | 195 | 0 |
| ptb | plain | 143 | 248 | 519 | 825 | 1033 | 3645 | 490 |
| ptb | best | 2208 | 1607 | 1281 | 813 | 498 | 484 | 12 |
| rna | plain | 26863 | 533 | 129 | 0 | 0 | 0 | 0 |
| rna | best | 27494 | 31 | 0 | 0 | 0 | 0 | 0 |
| dblp | plain | 107502 | 27063 | 33 | 0 | 0 | 0 | 0 |
| dblp | best | 134598 | 0 | 0 | 0 | 0 | 0 | 0 |
| python | plain = best | 140317 | 0 | 0 | 0 | 0 | 0 | 0 |
| treefam | plain | 3787 | 1732 | 377 | 131 | 67 | 88 | 0 |
| treefam | best | 6159 | 0 | 22 | 1 | 0 | 0 | 0 |

`UB - TED` of the results that were NOT accepted ("best"): sentiment 1862 /
1485 / 739 / 305 / 195 (slack 1 / 2 / 3 / 4 / 5-9), ptb 546 / 768 / 626 / 439 /
461 / 12, rna 27 with slack 1, treefam 10 with slack 2 and 1 with slack 3,
dblp none. `LB = UB` (distance known exactly without TED) for 26586 of the
27498 accepted rna pairs, 128529 of 134598 dblp, 4213 of 6171 treefam, 3248 of
6400 sentiment, 806 of 4042 ptb, all 140317 python pairs.

## When it helps

* **Helps a lot** when the lower bound is precise and verification dominates:
  treefam 12-19x end to end (8.9-10.6 s -> 0.55-0.75 s), python 10-19x (2.6-4.2 s ->
  0.21-0.26 s), rna 2-7x (0.18-0.32 s -> 0.04-0.08 s; small, noisy numbers). The
  survivors are near-duplicates, the alignment is a tree mapping almost always,
  and the check is linear.
* **dblp**: verification disappears (2.2-3.0 s -> 5 ms) but the lower-bound
  pass over 14.7 M candidates (9-12 s) is the bottleneck, so the total gain is
  20-40 % in these runs. Only a candidate index helps further there.
* **sentiment, ptb** (k close to the tree size): 58 % of the results are
  accepted, but 60 % of the survivors are non-results on which every attempt
  is wasted, and the pairs that remain are the expensive ones. Net: verify
  time about -35 % / -30 %, total about -20 % (9.0-10.0 s -> 7.0-7.5 s and
  12.6-14.5 s -> 10.8-10.9 s), at 0.6 / 1.0 s filter cost. For
  these datasets the bound is simply not tight enough (results cluster at
  `TED ~ k`, typical slack 1-4); a stronger upper bound (e.g. constrained edit
  distance) would be the next thing to try.
* It never changes the result and never rejects; the worst case is the wasted
  filter time on non-results (bounded by a few alignments per survivor).

## Not done / negative

* Traceback tie-breaking by structural distance (four-region L1) was not
  implemented: the frontier DP only records furthest-reaching paths, so the
  alternative alignments one would want to choose between are mostly not in the
  recorded frontier; the greedy augmentation repairs the same cases after the
  fact (dblp 83.9 % -> 100 %).
* Deeper tolerance ladders: no additional accepts (see above).
* Single-pass recording for all candidates: slower than two-phase (see above).
* "Identical trees" needs no special case: distance 0 -> the alignment is the
  identity -> the linear chain check accepts it.
* swissprot was not run (memory/time).

## CLI

`--ub-accept` requires `--verify`. With method `sed-struct` one combined filter
(`SED-STRUCT+UB`: reject by lower bound, accept by upper bound, shared index)
replaces the plain lower-bound filter. With any other method (including
`none`) the method's own filter stays and an accept-only filter `UB-ACCEPT`
is appended; it builds its own `sed-struct` strings with the
`--sed-traversal-*` kinds and never rejects (a pair whose strings are further
apart than `k` is passed on as `Verify`, so the counters still describe the
chosen method).
