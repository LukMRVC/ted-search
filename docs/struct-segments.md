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
