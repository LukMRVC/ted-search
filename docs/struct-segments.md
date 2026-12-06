# Segment (pigeonhole) index over preorder with structure-aware keys

Crate `lib/ted-idx-segments`, CLI `--source segments`. A `CandidateSource`
for exact threshold search under unit-cost tree edit distance: given a query
`(Q, k)` it returns a subset of the size window that contains every tree `T`
with `TED(Q, T) <= k`.

It lifts the string partition indexes (Pass-Join; HS-tree of Yu, Wang, Li,
Zhang, Deng, Feng, VLDB Journal 2017) to trees. The lifting is our own
derivation, not a published result, so the proofs are given in full
(section 2) and are checked by randomized tests on explicit edit mappings
(section 5). **Outcome of the check: Claims 1-3 as proposed are correct; no
counterexample was found and none exists (proofs below).** Two additions that
are not in the original proposal are proved and used as well: the *counting*
form of the pigeonhole argument (Lemma 1') and the *multi-match-aware* shift
restriction (Lemma 4).

## 1. Definitions

*Trees.* Ordered, labeled, rooted. `|T|` = number of nodes. Positions are
0-based preorder ranks. The node at position `i` has label `l_i` and subtree
size `s_i` (including itself); its subtree is the interval `[i, i + s_i - 1]`.
`x` is an ancestor of `y` iff `x < y <= x + s_x - 1`.

*Edit mapping.* `M ⊆ V(Q) × V(T)`, one-to-one, such that for all
`(u,t), (u',t') ∈ M`: `u` is an ancestor of `u'` iff `t` is an ancestor of
`t'`, and `u` is to the left of `u'` iff `t` is to the left of `t'`
("to the left" = precedes in preorder and is not an ancestor). Consequently
`M` is monotone in preorder (and in postorder). `cost(M)` = unmapped `Q` nodes
(deletions) + unmapped `T` nodes (insertions) + mapped pairs with different
labels (relabels). `TED(Q, T) = min_M cost(M)` (Tai / Zhang-Shasha). Fix `M`
with `cost(M) = c <= k`. An *operation* is an unmapped node or a relabelled
pair; there are `c` of them.

*Partition.* The preorder string of `T` (`n = |T|`) is cut into `m`
contiguous non-empty segments. The implementation uses
`start(n, i, j) = floor(j * n / 2^i)`, `j = 0..2^i`, for level `i`
(`m = 2^i` segments); all segments are non-empty iff `n >= 2^i`, and the
boundaries of level `i` are boundaries of level `i + 1`. The rule depends on
`(n, i, j)` only, so a query can recompute every segment's start and length
for any data size without looking at a tree.

*Touched.* A segment of `T` is *touched* by an operation if (a) the operation
is an unmapped `T` node of the segment, (b) it is a relabelled pair whose `T`
node is in the segment, or (c) it is an unmapped `Q` node that lies, in the
preorder of `Q`, between the images of two nodes at consecutive positions
`i, i + 1` that are both in the segment and both mapped. A segment touched by
no operation is *untouched*.

*Clipped size.* For a fragment `[a, b]` of a preorder string and a position
`i` in it: `c_i = s_i` if `i + s_i - 1 < b` (the subtree closes strictly
inside the fragment), else `c_i = CLIP`. The *key* of the fragment is the
sequence `(l_a, c_a), ..., (l_b, c_b)`.

## 2. Claims and proofs

**Lemma 1 (pigeonhole; Claim 1).** Every operation touches at most one
segment. Hence if `m >= k + 1`, at least one segment is untouched, and all
nodes of an untouched segment `[a, b]` are mapped, with equal labels, onto
consecutive preorder positions `[a', a' + (b - a)]` of `Q`.

*Proof.* (a) and (b) name one `T` node, which lies in one segment. (c): let
`u` be an unmapped `Q` node. By monotonicity the mapped `Q` nodes before `u`
are the images of a prefix of the mapped `T` nodes, so there is at most one
pair of consecutive *mapped* `T` nodes whose images enclose `u`; it touches a
segment only if these two are at adjacent positions inside one segment. So
`u` touches at most one segment. With `c <= k < m` operations some segment is
untouched. In it, all nodes are mapped (no (a)) with equal labels (no (b)).
Take adjacent positions `i, i + 1` in it with images `x < y`. No unmapped `Q`
node lies between `x` and `y` (no (c)), and no mapped one either: it would be
the image of a `T` node strictly between `i` and `i + 1` by monotonicity. So
`y = x + 1`. ∎

**Lemma 1' (counting form).** At least `m - c >= m - k` segments are
untouched. (Same proof: `c` operations touch at most `c` segments.)

**Lemma 2 (shape is preserved; Claim 2).** Let `[a, b]` be an untouched
segment of `T` with image `[a', b']` in `Q` (`b' - a' = b - a`), `i` a
position in it, `i' = i + (a' - a)` its image, `s_i`, `s'_i'` the subtree
sizes. Then

* if `i + s_i - 1 < b` then `s'_i' = s_i`;
* if `i + s_i - 1 >= b` then `i' + s'_i' - 1 >= b'`.

So the keys (label, clipped size) of the `T` segment and of the `Q` fragment
`[a', b']` — each clipped relative to its own last position — are identical.

*Proof.* Only the two directions of ancestor preservation are used.
Case `i + s_i - 1 < b`: positions `i+1 .. i+s_i-1` are descendants of `i`
and lie in the segment, so their images `i'+1 .. i'+s_i-1` are descendants
of `i'`: `s' >= s_i`. Position `i + s_i <= b` is in the segment and is not a
descendant of `i`, so its image `i' + s_i` is not a descendant of `i'`; the
descendants of `i'` form the contiguous interval `[i'+1, i'+s'-1]`, hence
`s' <= s_i`. Case `i + s_i - 1 >= b`: all of `i+1 .. b` are descendants of
`i`, so all of `i'+1 .. b'` are descendants of `i'`, i.e.
`i' + s' - 1 >= b'`. ∎

*Boundary cases.* (1) Subtree ends exactly at `b` (`i + s_i - 1 = b`): this
must be CLIP, not the exact size. In `Q` the image's subtree may extend past
`b'`: an unmapped `Q` node right after the run can be a descendant of `i'`
(inserting a last child below `i'` is one operation that touches no segment).
The test suite confirms it: treating "ends exactly at `b`" as an exact size
loses results (mutation test, section 5). (2) The last node of a segment is
always CLIP (`s >= 1`). (3) A deleted `Q` node immediately after the run
cannot break the first case: there `i' + s_i` is inside the run and already
bounds the subtree of `i'`. (4) Conversely a `T` subtree that continues past
`b` may map to a `Q` subtree that ends exactly at `b'` — both are CLIP.
(5) Equivalent formulation: the two fragments induce the same labeled ordered
forest (parent of a node = its parent if inside the fragment). Depth
*differences* between consecutive nodes are NOT preserved (deleting an
ancestor that lies before the fragment changes them), which is why the key
uses clipped sizes and not depths.

**Lemma 3 (position and global structure; Claim 3).** Let the untouched
segment start at `T` position `p`, its image at `Q` position `q`, `d = q - p`,
`D = |Q| - |T|`, `len` its length. Then

1. `|d| + |D - d| <= c <= k`;
2. for the first nodes `t = T[p]`, `u = Q[q]` (a mapped pair), with
   `left/anc/foll/desc` = number of nodes to the left / proper ancestors /
   to the right / proper descendants:
   `|left(t)-left(u)| + |anc(t)-anc(u)| + |foll(t)-foll(u)| + |desc(t)-desc(u)| <= c <= k`.

*Proof.* (1) Every operation concerns a node before the run (`T` position
`< p` or `Q` position `< q`) or after it; the run itself has none. Before:
`p` nodes of `T`, `q` of `Q`; by monotonicity mapped nodes before `p` have
images before `q` and vice versa, so if `x` pairs are mapped, the operations
before are at least `(p - x) + (q - x) >= |q - p|`. After: likewise at least
`|(|Q| - q - len) - (|T| - p - len)| = |D - d|`. (2) For a mapped pair
`(u, t)` every other mapped pair lies in the same of the four regions on both
sides (definition of an edit mapping). So for each region the two cardinalities
differ by at most the number of unmapped nodes of `Q` and `T` in that region;
the regions are disjoint, so the sum is at most the number of unmapped nodes
`<= c`. ∎

(2) implies (1) since `left + anc = p` and `foll + desc = n - 1 - p`. Per
posting only `anc` (depth) and `desc + 1` (subtree size) are stored; `p`
follows from `(n, level, j)`.

**Lemma 4 (multi-match-aware shifts).** Number the segments `1..m`,
`m >= k + 1`. There is an untouched segment `i` whose shift satisfies
`|d_i| <= i - 1` and `|D - d_i| <= m - i`.

*Proof.* For an untouched segment `i` let `B_i` / `A_i` be the number of
operations before / after its run (as in Lemma 3), `B_i + A_i = c`,
`|d_i| <= B_i`, `|D - d_i| <= A_i`. Call `i` *L-bad* if `B_i >= i` and
*R-bad* if `A_i >= m - i + 1`; we need an untouched segment that is neither.
Operations touching a segment `< i` are before the run of `i`, those touching
a segment `> i` are after (for type (c): the unmapped `Q` node lies between
images of nodes of that segment, which are on the same side of the run by
monotonicity). Let `i_1 < ... < i_r` be the untouched segments.
(i) `i_1` is not R-bad: the `i_1 - 1` segments before it are touched by
distinct operations, so `B >= i_1 - 1` and `A <= c - i_1 + 1 <= m - i_1`.
(ii) Symmetrically `i_r` is not L-bad. (iii) If `i_a` is L-bad then
`i_{a+1}` is not R-bad: all segments strictly between are touched by distinct
operations that are after the run of `i_a` and before the run of `i_{a+1}`,
so `B_{i_{a+1}} >= B_{i_a} + (i_{a+1} - i_a - 1) >= i_{a+1} - 1`, hence
`A_{i_{a+1}} <= c - i_{a+1} + 1 <= m - i_{a+1}`. Walk the list: `i_1` is not
R-bad; if it is not L-bad we are done, else `i_2` is not R-bad, and so on;
the last one is never L-bad. ∎

Lemma 1' and Lemma 4 are both necessary conditions and are tested together:
a tree is a candidate only if at least `m - k` distinct segments match at some
admissible shift (Lemma 3.1) AND at least one of the matches is at a
multi-match-aware shift. When `m = k + 1` only the multi-match-aware shifts
are probed.

**Mirror image / postorder analogue.** TED is invariant under mirroring both
trees (reversing every child list). The preorder of the mirrored tree is the
reversed postorder of the tree. Applying Lemmas 1-4 to the mirrored trees
gives the postorder version: for a fragment `[a, b]` of the *postorder*
string, a node at postorder position `i` (subtree = `[i - s_i + 1, i]`) keeps
its size if the subtree *starts strictly inside* (`i - s_i + 1 > a`) and is
CLIP otherwise. `--segment-mirror` builds this second index (over mirrored
preorder) and intersects the two candidate sets; both are supersets of the
result, so the intersection is sound.

## 3. The index

For every tree (id = position in the size-sorted collection, size `n`), every
level `i = 0..=L` with `2^i <= n`, every segment `j < 2^i`:

    key     = (n, level i, segment j, hash64 of the (label, clipped size) sequence)
    posting = (tree id, depth of the first node, subtree size of the first node)

`2^(L+1) - 1` postings per tree with `n >= 2^L`. The hash is a polynomial hash
modulo `2^64` over mixed 64-bit symbol values, finished with a 64-bit mixer;
a collision can only add a candidate (it is never used to reject), so
collisions do not affect soundness. Because the clipped nodes of a fragment
`[q, e)` are exactly the ancestors-or-self of the node at `e - 1` that lie at
positions `>= q`, the hash of any fragment of the query is the O(1) window of
unclipped prefix hashes plus one correction per clipped node (walk up the
parent chain: `min(len, depth)` steps) — no O(len) rehash per probe.

**Query `(Q, k)`**, window = trees with size in `[|Q| - k, |Q| + k]`:

1. `level = ceil(log2(k + 1))`, `m = 2^level`. If `level > L`: return the
   whole window (counted as `fallback_level`).
2. Trees with `n < m` have no such partition: returned unfiltered
   (`fallback_small`).
3. For every size `n >= m` present in the window, every segment `j` with
   start `p` and length `len`, the admissible shifts are
   `{d : |d| + |D - d| <= k, 0 <= p + d, p + d + len <= |Q|}` (if `m = k + 1`
   additionally `|d| <= j`, `|D - d| <= m - 1 - j`). The postings of group
   `(n, level, j)` are matched against the query fragments
   `Q[p + d, p + d + len)` (clipped relative to the fragment's own end) in
   one of two equivalent ways, chosen per group: *probe* = one point lookup
   per shift (binary search on the hash inside the group); *scan* = read the
   group once and look every posting hash up in a per-length table of all
   query fragments (used when the group has fewer postings than there are
   shifts). A hash match counts if the four-region test of Lemma 3.2 passes.
4. Candidates = fallback trees ∪ trees with `>= m - k` distinct matching
   segments and one match at a multi-match-aware shift. Ascending, no
   duplicates, inside the window.

Tolerant quantities (shift, regions) are posting payload tested at probe
time; nothing that depends on `k` is baked into the key, so one index serves
every `k <= 2^L - 1` (default `L = 7`: `k <= 127`); larger `k` falls back
completely.

Options: `extra_levels = x` uses, per data size, up to `x` levels above the
minimal one (finer partition, `2^level - k` matches required — sound by Lemma
1' for any `m >= k + 1`); `min_seg_len` returns trees unfiltered instead of
probing partitions with very short segments.

## 4. Layout on 8 kB pages

One B+-tree over the composite key `(n, level, j, hash)`, non-unique, with
the posting as the rest of the index tuple. Everything is fixed width:

| field | type | bytes |
|---|---|---:|
| `n` | uint32 | 4 |
| `level` | uint8 | 1 |
| `j` | uint16 (`j < 2^15`) | 2 |
| pad | | 1 |
| `hash` | uint64 | 8 |
| `tree id` | uint32 (or a 6-byte heap TID) | 4 |
| `depth` | uint32 (uint16 suffices for most data) | 4 |
| `subtree size` | uint32 | 4 |

28 bytes per leaf tuple (+ item pointer/tuple header of the host system; with
a 4-byte line pointer and no per-tuple header ≈ 250 tuples per 8 kB leaf). No
field is variable-length, nothing needs overflow/TOAST pages: the variable
part (the fragment) is replaced by its 64-bit hash, and the trees themselves
stay in the heap/table and are only read for candidates.

Refinements: (a) the leading columns `(n, level, j)` are constant over long
runs — prefix-compress them per page (page header stores them once; the leaf
tuple shrinks to `hash + posting` = 20 bytes, ≈ 400 per page), or (b) keep a
separate small directory B+-tree `(n, level, j) -> first leaf page, count`
and store each group as a run of pages of `(hash, tree, depth, size)` sorted
by hash; this is what the in-memory implementation does (`dir` hash map + two
parallel arrays). Internal pages hold `(n, level, j, hash) -> child`,
16 + 4 bytes per entry, fan-out ≈ 400, so a 5 M-posting index (dblp) is 3
levels deep.

Access paths: *probe* = one B+-tree descent per `(n, level, j, hash)` then a
short forward scan over equal keys (cached upper levels: 1 leaf page per
probe); *scan* = one descent to `(n, level, j, -inf)` then a sequential leaf
scan of the group, `ceil(g / 400)` pages for a group of `g` postings. The
planner-side rule "scan iff g < number of shifts" needs `g`, available from
the directory or from page-level counts. A query touches only the keys with
`n ∈ [|Q| - k, |Q| + k]` and one level, i.e. a contiguous key range per
`(n, level)`: `2k + 1` sizes × `m` groups.

Size: `trees × (2^(L+1) - 1) × 28` bytes at most (less for trees smaller than
`2^L`); building it is one pass per tree (O(n) per level thanks to the
windowed hash) plus a sort — a bulk load.

Updates: inserting a tree adds its `<= 2^(L+1) - 1` tuples; deleting removes
them; no other tuple changes (the partition rule depends on the tree's own
size only).

## 5. How soundness was tested

`lib/ted-idx-segments/tests/soundness.rs` (run by `cargo test --workspace`):

* **Claims on explicit mappings** (`claims_hold_on_explicit_mappings`): 6000
  random trees (alphabets of 1-3 labels; random / deep / flat shapes; 1-63
  nodes) are edited by 0..n+8 random operations — relabel, delete (children
  move up, including deleting a unary root), insert (adopting a consecutive
  run of children, including a new root) — while node identities are tracked.
  "Same identity" is an edit mapping of known cost `c`. For `k ∈ {c, c+1,
  c + random}`, for the minimal level and the one above, for the tree and its
  mirror image, the test asserts directly: at least `m - c` untouched
  segments (Lemma 1'); for each untouched segment the per-node clipped sizes
  and the fragment hashes are equal (Lemma 2), `|d| + |D - d| <= k` and the
  four-region L1 bound (Lemma 3); one untouched segment at a multi-match-aware
  shift (Lemma 4). The test also asserts that it is not vacuous (> 10^4
  tree pairs with enough nodes, > 5·10^4 untouched segments checked, > 500
  cases where exactly `m - c` segments are untouched, i.e. the bound is
  tight).
* **Edited tree is returned** (`source_returns_edited_tree`): 4000 such pairs,
  the source is built over the original tree plus distractors and queried
  with the edited tree for `k` = number of operations, slightly more, much
  more, and beyond the tree size; in 31 configurations (max level 0/2/4/7,
  mirror on/off, probe/scan/auto, extra levels, min segment length,
  ablations). Also asserts sorted duplicate-free output inside the window and
  that probe, scan and auto return identical sets.
* **Brute force** (`candidates_contain_all_results_bruteforce`): 6 random
  collections of 230 trees with near-duplicates, 50 queries each,
  `k ∈ {0..5, 7, 8, 11, 16}`; candidates ⊇ `{T : ted_k(Q, T) <= k}` for every
  configuration, and the engine with the source (no pair filter) returns
  exactly the brute-force result.
* Unit tests: the O(1)+walk fragment hash equals the definition for every
  fragment of 300 random trees (both orientations); the partition rule
  (cover, nesting, non-empty iff `n >= 2^i`).
* **Mutation checks** (done by hand, not kept in the code): each of the
  following deliberate errors makes the last two property tests fail within
  the first cases — "subtree ends exactly at the fragment end keeps its exact
  size" (the boundary case of Lemma 2), region bound `k - 1`, required count
  `m - k + 1`, multi-match-aware bound `|d| < j`.
* **Datasets**: with `--source segments` (default options, and with every
  option combination listed in section 6) the `query,tree` result files are
  byte-identical to the foundation's `sed-struct --verify` results on
  sentiment, ptb, rna, dblp, python and treefam.

## 6. Measurements

Release build, single query thread, 100 queries per dataset, pair filter
`sed-struct` (reversed-preorder + preorder), `--segment-max-level 7`.
Counters are deterministic sums over the 100 queries. The machine was shared
with 4-5 other benchmark/build jobs (load average ≈ 12 on 4 cores), so all
times are noisy; see the A/B runs below.

### 6.1 Counters, default options

The queries of every dataset are small trees: `|Q|` is the query size; data
sizes in the window are `|Q| ± k`.

| dataset | \|Q\| | k | level (segments) | window | candidates from index | of them fallback | rejected by sed-struct | verified | verified baseline | results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| sentiment | 37-39 | 29-31 | 5 (32) | 883664 | 834949 (94.5%) | 376984 | 805840 | 29109 | 29109 | 10990 |
| ptb | 70-75 | 50-62 | 6 (64) | 355462 | 347862 (97.9%) | 162282 | 331791 | 16071 | 16071 | 6903 |
| rna | 12 | 4-6 | 3 (8) | 121691 | 70475 (57.9%) | 201 | 42939 | 27536 | 27536 | 27525 |
| dblp | 25 | 11-12 | 4 (16) | 14671217 | 2943251 (20.1%) | 59317 | 2808461 | 134790 | 134790 | 134598 |
| python | 50 | 3-4 | 2-3 (4-8) | 343544 | 259000 (75.4%) | 0 | 118683 | 140317 | 140317 | 140317 |
| treefam | 174-179 | 41-66 | 6-7 (64-128) | 50781 | 48344 (95.2%) | 563 | 42146 | 6198 | 6198 | 6182 |

`candidates = rejected + verified`; no pair is accepted without TED. The
number of verified pairs is the same as without the index on every dataset:
on this data the index never removes a pair that `sed-struct` would keep, so
its only effect is that the lower bound is computed for fewer pairs.

Probe cost and index size:

| dataset | point probes / query | postings scanned / query | hash hits / query | candidate phase ms (100 q) | postings | groups `(n,level,j)` | bytes in memory | build ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| sentiment | 12275 | 3857 | 207093 | 662 | 508919 | 7175 | 10.4 MB | 218 |
| ptb | 35592 | 78158 | 86094 | 496 | 389940 | 27599 | 8.5 MB | 141 |
| rna | 263 | 56 | 3992 | 13 | 2633609 | 58207 | 54.1 MB | 1103 |
| dblp | 2590 | 128 | 576505 | 851 | 4994560 | 14721 | 100.8 MB | 1164 |
| python | 285 | 0 | 11935 | 34 | 10103128 | 1338067 | 234.4 MB | 5035 |
| treefam | 12963 | 18331 | 42424 | 231 | 1243192 | 730507 | 42.4 MB | 754 |

(20 bytes per posting + 24 per group directory entry + 4 per tree. Build is
parallel and includes sorting.) The `k^3` growth of the probe count
(sizes × segments × shifts) is visible on sentiment/ptb/treefam; the
scan direction caps it at the number of postings in the window's groups,
which is what keeps ptb and treefam below 0.5 s per 100 queries.

### 6.2 What each ingredient contributes (candidates from the index)

| dataset | default | no count filter (1 segment suffices) | no payload test | + mirror index | extra levels 1 / 2 / 4 | min segment length 2 |
|---|---:|---:|---:|---:|---:|---:|
| rna | 70475 | 117781 | 72211 | 61703 | 69484 / 69484 / 69484 | - |
| dblp | 2943251 | 13671077 | 2943251 | 2712254 | 2943120 / 2943120 / 2943120 | 13968297 |
| sentiment | 834949 | - | - | - | - | 853770 |
| ptb | 347862 | - | - | - | - | 354542 |
| treefam | 48344 | - | - | - | - | 48975 |
| python | 259000 | - | - | 140357 | - / 144257 / - | - |

* The **counting pigeonhole (Lemma 1') is what makes the index work** when
  segments are short: with "one matching segment" dblp keeps 93% of the
  window, with "5 of 16" it keeps 20%. It costs nothing extra.
* The **four-region payload test** removes almost nothing once the clipped
  sizes are in the key and the shift is bounded (dblp: 984 of 57.6 M hash
  hits; rna: 3%). It is kept because it is free of soundness risk and cheap,
  but 8 of the 12 payload bytes could be dropped at little loss on this data.
* The **mirror (postorder-type) index** prunes another 8-12% of the
  candidates on rna / dblp at twice the probe cost and memory. On python it
  is decisive: 259000 → 140357 candidates for 140317 results, i.e. only 40
  false candidates in 100 queries are left for the lower bound to reject
  (the preorder index alone leaves 118683).
* **Extra levels** need `n >= 2^(level+1)`: no room on rna / dblp (no
  change). On python (`|Q| = 50`, `k = 4`: 8 segments of ≈ 6 nodes, 4 must
  match) two extra levels (32 segments of 1-2 nodes, 28 must match) cut the
  candidates from 259000 to 144257 (3940 false) at 4.3× the probes. With few
  edits, many short segments localise the edits better than few long ones:
  "4 of 8" tolerates any amount of difference inside 4 segments, "28 of 32"
  only inside 4 much shorter ones.
* **Both together on python** (`--segment-mirror --segment-extra-levels 2`):
  140317 candidates for 140317 results — the index alone returns exactly the
  answer on all 100 queries (the lower bound rejects nothing), at 2461 probes
  per query and ≈ 223 ms of probing per 100 queries (single run).
* **Very short segments**: probing length-1/2 segments is worth it only when
  several of them must match and a single probe is selective. dblp (`n ≈ 25`,
  16 segments, 4-5 must match, ≤ 12 shifts, a probe hits ≈ 3% of its group):
  yes, this is where 80% of the window is pruned; refusing to probe them
  (`--segment-min-len 2`) returns 95% of the window. sentiment / ptb
  (`k ≈ n`: 1-3 of 32, resp. 2-14 of 64 must match, 30-60 shifts each): no —
  probing costs 0.5-0.7 s per 100 queries and prunes 2-6% of the window; with
  `--segment-min-len 2` the candidate phase costs 10-16 ms and returns 2%
  more candidates. treefam at `k >= 64` needs 62-64 of 128 one-node segments
  and still keeps 95%: with ±64 shifts and few distinct labels almost every
  one-node segment matches somewhere. So neither a fixed minimum length nor
  the ratio `(2^level - k) / 2^level` alone is a safe automatic rule; a rule
  would have to estimate (shifts × per-probe selectivity) against the
  required count. Not implemented; the default probes everything.

### 6.3 Timing (noisy machine)

Alternating runs baseline / segments / baseline / segments, each run the
best of `--runs 3` (rna: 5) passes over the 100 queries; ms per 100 queries.
"filter side" = candidate phase + pair-filter phase, the part the index can
change (verification is identical work in both).

| dataset | run | candidate ms | filter ms | filter side | verify ms | total ms |
|---|---|---:|---:|---:|---:|---:|
| dblp | baseline #1 | 11 | 8160 | 8172 | 1976 | 10148 |
| dblp | segments #1 | 755 | 1798 | 2554 | 1954 | 4509 |
| dblp | baseline #2 | 16 | 7962 | 7978 | 1853 | 9832 |
| dblp | segments #2 | 830 | 1909 | 2738 | 2125 | 4864 |
| rna | baseline #1 / #2 | 0.1 / 0.1 | 27.8 / 27.7 | 27.9 / 27.8 | 143 / 143 | 171 / 171 |
| rna | segments #1 / #2 | 15.8 / 6.6 | 23.2 / 19.4 | 39.0 / 26.0 | 158 / 138 | 197 / 164 |
| python | baseline (1 pair only) | 3.5 | 133.7 | 137 | 2486 | 2624 |
| python | segments | 30.9 | 122.5 | 153 | 2708 | 2862 |

Single runs (not alternated, same noisy machine), ms per 100 queries:

| dataset | baseline (reference run): filter / total | segments: candidate + filter / total |
|---|---:|---:|
| sentiment | 5103 / 10128 | 662 + 6407 / 13834; rerun 349 + 3431 / 7217 |
| sentiment, `--segment-min-len 2` | | 16 + 3378 / 6819 |
| ptb | 4909 / 15546 | 496 + 4098 / 13013; rerun 446 + 3768 / 12149 |
| ptb, `--segment-min-len 2` | | 10 + 3730 / 11757 |
| treefam | 470 / 8202 | 231 + 569 / 9366; rerun 209 + 467 / 8111 |

On sentiment, ptb and treefam the differences between runs of the *same*
filter work (e.g. sentiment filter phase 5103 vs 6407 vs 3378 ms for
883664 / 834949 / 853770 pairs) are larger than anything the index could
save, so the only firm statement is the counter one: the index removes 2-6%
of the lower-bound computations there and adds 0.2-0.7 s of probing.

## 7. When it helps, when it does not

* **Helps: dblp** (150k trees, `n ≈ 25`, `k = 11-12`). The window is almost
  the whole collection (146k trees per query); the index returns 20% of it
  and the lower bound runs on 2.9 M instead of 14.7 M pairs. Filter side
  ≈ 8.0-8.2 s → 2.6-2.7 s, total ≈ 9.8-10.1 s → 4.5-4.9 s per 100 queries in
  alternating runs. This contradicts the expectation that short segments
  (`n/m ≈ 1.5`) are vacuous: with the counting pigeonhole they are not.
* **Precise but time-neutral: python** (`|Q| = 50`, `k = 4`). Default: 75%
  of the window is returned; with `--segment-mirror` 40.9% (140357 pairs, 40
  of them not results), with `--segment-extra-levels 2` 42.0%. With the
  mirror index the candidate set is practically the answer and the lower
  bound has almost nothing left to do — but the lower bound on 50-node trees
  costs only ≈ 0.5 µs per pair: filter side 137 ms (baseline) vs 153 ms
  (default index) in the alternating pair, and ≈ 86 ms filter + 46 ms probing
  with the mirror index in a single run — all within noise, and verification
  (≈ 2.5-3.2 s) dominates.
* **Neutral: rna** (`|Q| = 12`, `k ≈ 5`). The index removes 42% of the
  window, but the lower bound on such small trees is so cheap (0.23 µs per
  pair) that the saved filter time is of the same size as the probing time.
* **Does not help: sentiment, ptb, treefam** (`k` is 30-80% of `n`;
  the benchmark's treefam queries are 174-node trees with `k = 41-66`, not
  the `n >> k` regime the collection average of 2636 nodes suggests).
  43-46% of the window (sentiment, ptb) is smaller than `2^level` and must be
  returned unfiltered, the rest has 1-3-node segments of which almost every
  one matches at one of the 30-60 admissible shifts. 2-6% pruned for
  0.2-0.7 s of probing: use `--source window` (or `--segment-min-len 2`,
  which makes the source nearly free and nearly vacuous).
* **Never changes the verified set here**: on all six datasets the pairs
  that reach TED are exactly those of `sed-struct` alone. The index is a
  cheaper, weaker necessary condition of the same kind (labels + local
  structure under a positional constraint); its value is purely in avoiding
  lower-bound computations, i.e. it pays off where the window is large and
  the lower bound is not trivially cheap.
* The `n >> k` regime with long segments (hundreds of nodes per segment),
  where a partition index is at its best, does not occur in the six query
  workloads; swissprot was not run (1.2 GB input, the machine's memory was
  shared with other jobs — python alone needs ≈ 6 GB resident).

Memory/level choice: `L = 7` costs at most 255 postings (5.1 kB in memory,
7.1 kB on pages uncompressed) per tree and covers `k <= 127`. Levels above
`ceil(log2(k_max + 1))` are never used by a query (unless `extra_levels`), so
`L` should simply be that value for the largest threshold to be served;
levels cost geometrically, the top level is half of the index.

## 8. Limitations and possible follow-ups

* Probe count is `(#sizes present) × m × (#shifts)`; the scan direction
  bounds it by the postings of the window's groups, which is fine in memory
  but on pages means reading all leaf pages of the `(n, level)` ranges —
  comparable to reading the window's lower-bound signatures.
* The matches of different segments are not required to be consistent
  (monotone, with shifts whose differences are paid for by edits). A chain
  check over the matched `(segment, shift)` pairs would be a strictly
  stronger necessary condition, at the cost of keeping the matches per tree.
* Trees smaller than `2^level` are not filtered at all. A partition with
  exactly `k + 1` segments (Pass-Join style, one index per `k`) would filter
  trees with `k + 1 <= n < 2^level`, at the price of the "one index for every
  `k`" property.
