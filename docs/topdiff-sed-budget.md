# topdiff-sed: string-edit-distance error budgets for the exact verifier

Branch `ccr-ec4eb686-rejza8-03-topdiff-budget`. Code: `lib/ted-verify/src/sed_budget.rs`
(`ted_k_sed`, `ted_k_ws`, `ted_k_budget`, `Workspace`, `BudgetConfig`, `Counters`),
engine switch `SearchEngineBuilder::verifier`, CLI `--verifier <topdiff|topdiff-ws|topdiff-sed>`.

Question asked: verification (bounded TED, Touzet's KR-set algorithm "TopDiff") dominates query
time; can the string edit distance (SED) information that the `sed-struct` lower bound computes
for a pair be reused to make the verification itself cheaper?

Short answer: yes, but most of the gain is not where it was first expected. Per-pair *budgets*
from prefix/suffix SED remove 28-76 % of the subproblems but only 8-26 % of the DP cells; on their
own they give a modest gain on four datasets and a loss on two. What pays is a consequence of the
same argument one level deeper: a budget for every single **cell** of the forest-distance DP,
taken from the postorder tables (65-91 % fewer DP cells). Together with a reusable workspace this
makes verification 2x-5x faster than the foundation `ted_k` in CPU time on all six datasets
(measured numbers in section 5), with identical results.

## 1. What TopDiff does and where the budget enters

Notation: nodes are postorder ids. For a node `x` of `T1`: `D(x)` descendants, `A(x)` ancestors,
`L(x)` nodes to the left (before `x` in pre- and postorder, not ancestors), `R(x)` nodes to the
right (after `x` in both orders, not descendants). `|T1| = L + A + D + R + 1`.

An edit mapping `M` (one-to-one, ancestor- and order-preserving) that contains `x -> y` maps the
four classes of `x` only to the same classes of `y`. Hence its cost is at least
`|ΔL| + |ΔA| + |ΔR|` outside the subtrees and at least `|ΔD|` inside. The foundation uses exactly
this:

* `e_budget(x, y, k) = k - (|ΔL| + |ΔA| + |ΔR|)`: what a mapping of cost `<= k` containing
  `x -> y` can still spend inside the two subtrees;
* `k_relevant(x, y)`: `e_budget >= |ΔD|`. Only relevant pairs can be in a mapping of cost `<= k`;
* for every pair of keyroots that has a relevant pair on its two left paths, one banded
  forest-distance DP (`tree_dist`) is run over the top-most relevant nodes `(x_l, y_l)`. It
  computes `fd(i, j)` (first `i` postorder nodes of `T1_{x_l}` vs first `j` of `T2_{y_l}`) for
  `|i - j| <= e`, replaces values `> e` by infinity, and stores the subtree distances of all
  left-path pairs it passes.

**Why `e` must be the maximum over the left paths (`e_budget_max`).** One DP serves *all*
relevant pairs `(x', y')` on the two left paths, not only the top pair. A pair lower on the paths
can have a larger budget than the top pair (e.g. the top pair has unequal depths or right
contexts, a lower pair does not). If its subtree distance `d` satisfies
`e(top) < d <= e(x', y')`, the DP run with `e(top)` cuts it off, the caller that needs
`td(x', y')` reads infinity, and the final result becomes `k + 1` although `TED == k`. Upstream
took the budget of the top pair only; the foundation fixed this by taking the maximum over the
relevant left-path pairs. Any change of the budgets has to preserve exactly this: *the DP of a
keyroot pair must run with a band at least as large as the budget of every relevant pair on its
left paths*.

**The invariant that makes any budget scheme safe to reason about.** Let `M*` be the mapping of
an optimal run of the unbounded DP, with cost `TED <= k`. Call a subtree pair or a forest cell
*needed* if the traceback of `M*` passes through it. The bounded algorithm is exact iff every
needed value survives (is not replaced by infinity and is computed at all). Values that are not
needed may be anything `>=` their true value. Since every stored value is the cost of a real
edit script, the result can never be too small: a wrong budget can only produce `k + 1` for a
true result (a false negative), never a false positive.

So a budget scheme is sound iff, for every needed pair/cell, `budget >= its value`. Because
`cost(M*) <= k` and the cost splits into "inside" + "outside", it suffices that

    budget = k - LB_out,   LB_out <= cost of M* outside the pair/cell.

## 2. Outside lower bounds from string edit distance

### 2.1 Subtree pairs (the idea as given)

Let `(x, y)` be in `M`. In **postorder** the subtree of `x` is the interval
`[x - D(x), x]`, so the outside of `T1_x` is a prefix (the `L` nodes) and a suffix (`A` and `R`
nodes). `M` preserves postorder and maps outside nodes to outside nodes, and a node before the
interval can only map to a node before the interval. Restricted to the two prefixes, `M` is an
order-preserving partial matching of two strings, i.e. a string alignment, and its cost
(unmatched nodes + label mismatches) is at least the SED of the prefix label strings; same for the
suffixes. With `F(i, j)` = SED of the postorder prefixes of lengths `i`, `j` and `G(i, j)` = SED
of the suffixes starting at `i`, `j`:

    LB_post(x, y) = F(L(x), L(y)) + G(x + 1, y + 1)

In **preorder** the subtree is `[pre(x), pre(x) + D(x)]` with `pre(x) = L(x) + A(x)`; the prefix
holds `L` and `A`, the suffix `R`:

    LB_pre(x, y) = Fpre(pre(x), pre(y)) + Gpre(pre(x) + D(x) + 1, pre(y) + D(y) + 1)

The step is correct as proposed. `LB_out = max(node-count bound, LB_post, LB_pre)`, the budget is
`k - LB_out`, a pair is relevant iff `budget >= |ΔD|`. All four tables are banded (`|i - j| <= k`
for `F`; the same band on the suffix lengths for `G`, which is stored as the forward table of the
reversed strings) and capped at `k + 1`; a cell outside the band or capped means `> k`, which
makes the pair irrelevant, as it must. The node-count test is evaluated first, and it implies that
all four lookups are inside their bands, so no bounds logic is needed in the scan.

The left-path maximum is handled as in the foundation, but computed for free: the relevance scan
visits every strip pair once, grouped by keyroot of `T1`, and keeps per keyroot pair the top-most
relevant nodes and the largest budget (`KrEntry`). No second pass over the left paths
(`e_budget_max`) and no hash map (a stamp array over the keyroots of `T2`).

### 2.2 Structural restriction (the sed-struct idea), and which tolerance is valid

`sed-struct` only lets two nodes be aligned if their structural coordinates differ by at most the
remaining budget. For prefix/suffix tables the question is what "remaining" means. Both of the
following are sound; the implementation uses their combination (`BudgetConfig::structural`):

* static: a pair `u -> v` of a mapping of cost `<= k` satisfies `|ΔL| + |ΔA| + |ΔD| + |ΔR| <= k`;
* dynamic, forward table: when the DP aligns `u` and `v` coming from cell `(i, j)`, any valid
  mapping whose alignment passes through this step has prefix cost `>= F(i, j)` (induction along
  its alignment path: deletions and insertions are never restricted, and the restricted step is
  allowed for this mapping because `F(i, j) + cost(u, v) + |Δrem| <= cost(M) <= k`). Here `rem`
  are the two classes that lie after the node in the traversal (postorder: `A`, `R`; preorder:
  `D`, `R`) and `cov` the two before it. The test is

      max(F(i, j), |Δcov0| + |Δcov1|) + cost(u, v) + |Δrem0| + |Δrem1| <= k.

  For the backward tables `cov` and `rem` swap.

`|Δrem0| + |Δrem1|` is exactly `max(|Δsum|, |Δdiff|)` of the sed-struct symbols, so this is the
sed-struct condition (plus the cost of the pair itself and the static bound on the consumed side).
The table computed this way is a lower bound on the prefix cost of every valid mapping of cost
`<= k` at every cut the mapping is consistent with, which is all section 2.1 uses. What would
*not* be sound is to use a tolerance relative to a budget smaller than the global `k` (e.g. the
pair budget of some subtree): the tables are shared by all pairs.

### 2.3 Cell budgets and the corridor (new; this is what pays)

The same argument applies to every cell of a forest DP, not only to its subtree cells. Take the DP
of keyroots `(kx, ky)`; all nodes on a left path share their leftmost leaf, so with
`x_off = L(kx)`, `y_off = L(ky)` the cell `(i, j)` stands for the postorder intervals
`[x_off, x_off + i)` and `[y_off, y_off + j)`. If the cell is needed, the traceback of `M*`
reaches it, which means that `M*` maps

* the postorder prefix `[0, x_off)` to `[0, y_off)` (left of both subtrees),
* the forest prefix to the forest prefix with cost exactly `fd(i, j)`,
* the postorder suffix `[x_off + i, n1)` to `[y_off + j, n2)`,

and nothing across. (Pairs fixed earlier in the traceback lie after both prefixes; pairs outside
the two subtrees are on the same side of them because `M*` contains the left-path pair that
caused this DP.) Therefore, for every needed cell,

    fd(i, j) <= k - F(x_off, y_off) - G(x_off + i, y_off + j)        (cell budget)
    F(x_off + i, y_off + j) + G(x_off + i, y_off + j) <= k            (corridor)

The second line does not depend on the subproblem: per postorder prefix length `gi` of `T1` the
column range `[cor_lo(gi), cor_hi(gi)]` in which `F + G <= k` is computed once per pair by
scanning inwards from both ends of the band (cost proportional to the trimmed part). A DP row is
clamped to that range in O(1); inside it a computed value above the cell budget becomes infinity.
At a left-path cell the cell budget equals the postorder pair budget of 2.1, so the subtree
distances are cut consistently.

The corridor also prunes the relevance scan: a mapping containing `x -> y` splits both postorder
strings right after `x` and `y`, so only the `y` with `(x + 1, y + 1)` in the corridor are
examined at all.

Only the postorder tables can do this (a forest prefix is a postorder interval, not a preorder
one). To make empty or short rows cheap the DP keeps, per row, the column range that has been
written; a read outside it is infinity, and a row is extended by the few cells the next row reads.

### 2.4 Narrower bands (applies to the tables and to the strip of every variant)

A cut `(i, j)` of the two postorder (or preorder) strings that a mapping of cost `<= k` is
consistent with has prefix cost `>= |j - i|` and suffix cost `>= |(j - i) - (n2 - n1)|`. So only
the diagonals `d = j - i` with `|d| + |d - (n2 - n1)| <= k` matter (Ukkonen's band): about `k + 1`
diagonals instead of `2k + 1`, fewer when the sizes differ. The string tables compute only these
cells (the rest holds `k + 1`; the lower-bound induction of 2.2 runs along the alignment path of
the mapping, which never leaves the band, so cut-off neighbours inside a `min` do no harm), and
the relevance scan of all workspace variants visits only these `y` per `x` (the pairs it skips
fail the node-count test anyway).

### 2.5 Order of the subproblems

The foundation processes keyroot pairs in reverse order of first discovery in its strip scan.
With a different relevance predicate I did not want to depend on that order, so subproblems run
in ascending `(keyroot_1, keyroot_2)` order. A DP of `(kx, ky)` only reads subtree distances of
pairs inside `T1_kx x T2_ky` whose keyroots are `<=` componentwise and not both equal, so this is
a topological order for any predicate. (With node-count budgets the new code runs exactly the
same subproblems and cells as the foundation on all six datasets, and I found no pair on which
the foundation order gives a different result, but I have not proved the foundation order safe.)

## 3. Implementation notes

* `Workspace` owns everything that used to be allocated per call: `td` (`n1 x (2k+1)`), `fd`
  (`(n1+1) x (2k+3)`), the string tables, scratch for the scan. Cells are `u16` (`k <= 16000`;
  above that the foundation is called). `td` is reset with one `fill` per call (0.6 MB for a
  treefam pair instead of allocating 2 x 2.4 MB of `f64`); `fd` needs no reset.
* The forward table is computed first; if its last cell is `> k` the call returns `k + 1` without
  any tree DP ("early exit").
* **Sharing the table with the filter: not done; the tables are recomputed inside the
  verifier.** The filter's `sed-struct` runs a Berghel-Roach diagonal scheme that keeps one row
  of furthest-reaching points, on reversed-preorder and preorder strings; the verifier needs full
  band tables of the *postorder* strings in both directions. Sharing would mean making the filter
  slower for the >95 % of pairs it rejects in order to save one of two tables on the pairs it
  passes. The measured cost of recomputing is the "sed" share in the tables below.
* Default configuration (`BudgetConfig::SED`, `--verifier topdiff-sed`): postorder tables only,
  plain SED (no structural restriction), pair + cell budgets, tables always built. The preorder
  tables, the structural restriction and the adaptive mode are implemented, tested and selectable
  through `BudgetConfig`, but off: see the measurements.
* `BudgetConfig::adaptive` (off by default) decides per pair, from a first node-count scan,
  whether the tables are worth building. Its estimate (DP cells) is too crude: it was slower than
  "always" on all six datasets (it ignores the per-subproblem overhead that the tables remove,
  and its second pass does not use the corridor). Kept as an experiment only.
* Not implemented: label-multiset bounds inside the subtree pair (optional in the task).

## 4. Soundness testing

`cargo test -p ted-verify` (9 new tests next to the 8 of the foundation), all configurations (11 `BudgetConfig`s: node-count, default,
everything on, each traversal alone, with/without structural restriction, cell budgets, adaptive)
against the brute-force reference of the foundation tests (a memoised forest recursion) and the
foundation `ted_k`:

* 4000 random pairs of trees with 1-13 nodes, alphabets of 1-3 labels, every `k` from 0 to
  `TED + 2`, both argument orders;
* 1500 perturbed copies (1-5 random renames / deletions / insertions);
* 2500 pairs of chains, stars, left combs, right combs, mixed with perturbed copies and random
  trees (these stress the left-path maximum: a chain is one left path, a right comb has only
  one-node left paths);
* `k = TED` and `k = TED - 1` on 3000 pairs (where a budget that is one too small shows);
* 300 medium trees (20-80 nodes) against the foundation; workspace reuse across very different
  sizes; both paths of the adaptive mode.

Mutation check (done by hand, not part of the suite): shrinking by one the cell budget, the
corridor, the corridor clamp of the scan, the structural tolerance, the pair budget or the Ukkonen
band each makes these tests fail.

`lib/ted-search/tests/verifier.rs`: the engine with each verifier, with and without the
sed-struct filter, equals all-pairs brute force on 300 trees x 60 queries.

Dataset level: `sed-struct --verify --verifier topdiff-sed` and `--verifier topdiff-ws` return
byte-identical result files to the foundation run on sentiment, ptb, rna, dblp, python, treefam
(section 5).

## 5. Results

All numbers: release build, single thread, 100 queries per dataset, pairs = what `sed-struct`
(reversed-preorder + preorder, as in `bench/run_bench.sh`) leaves for verification.

### 5.1 Back-to-back on the same pairs, same process (`verify_bench`)

CPU time of the verifying thread (`CLOCK_THREAD_CPUTIME_ID`), sum over the queries of the faster
of 2 rounds, variants run in rotating order; index construction (`TopDiffIndex::from_tree`) is
excluded and identical for all. The machine was shared with other jobs (load 6-15 on 4 cores)
during all measurements, so absolute times are inflated and noisy: the foundation's CPU time on
the same pairs differed by up to ~13 % between full runs, and e.g. the topdiff-ws / foundation
ratio on sentiment was between 0.63 and 0.71. Treat ratios as +-0.05; the counters are exact.
Every variant returned the same distance as the foundation on every pair (asserted).

| dataset | pairs | foundation CPU ms | topdiff-ws | topdiff-sed | sed / foundation | subproblems foundation -> sed | fd cells foundation -> sed | sed table cells | time split sed tables / scan / DP |
|---|---:|---:|---:|---:|---:|---|---|---:|---|
| sentiment | 29109 | 3573.3 | 2534.4 (0.71x) | 1827.3 | 0.51x | 4.93M -> 3.12M (-37%) | 303.5M -> 105.7M (-65%) | 39.1M | 8% / 10% / 82% |
| ptb | 16071 | 8079.0 | 5560.7 (0.69x) | 2851.9 | 0.35x | 4.97M -> 2.38M (-52%) | 781.4M -> 208.5M (-73%) | 78.4M | 8% / 8% / 84% |
| rna | 27536 | 136.2 | 86.2 (0.63x) | 65.0 | 0.48x | 0.53M -> 0.27M (-49%) | 7.9M -> 1.7M (-78%) | 3.2M | 31% / 18% / 48% |
| dblp | 134790 | 1670.0 | 981.6 (0.59x) | 481.5 | 0.29x | 7.71M -> 1.80M (-77%) | 89.5M -> 7.9M (-91%) | 67.2M | 48% / 17% / 33% |
| python | 140317 | 2353.4 | 1723.1 (0.73x) | 1184.5 | 0.50x | 4.05M -> 2.69M (-34%) | 198.4M -> 31.0M (-84%) | 68.1M | 33% / 14% / 53% |
| treefam | 6198 | 7795.1 | 5160.1 (0.66x) | 1521.2 | 0.20x | 10.50M -> 2.81M (-73%) | 701.4M -> 108.3M (-85%) | 113.9M | 19% / 13% / 69% |

"time split" is measured in a separate pass with three clock reads per call: string tables (incl.
building the strings and the corridor) / relevance scan / forest DPs.

Ablation, all variants (CPU ms and ratio to the foundation; `cells` = per-cell budgets + corridor,
`pair budgets only` = the idea as first stated; `adaptive` see section 3):

**dataset sentiment: 100 queries, 29109 verified pairs, 10990 results, index build 67.1 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 3573.3 | 1.00 | 4932697 | 303548294 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 2534.4 | 0.71 | 4932697 | 303548294 | 13907539 | 0 | 0 | 0 | 0% / 10% / 90% |
| post, plain, cells = **topdiff-sed** | 1827.3 | 0.51 | 3118168 | 105706092 | 6234737 | 39122950 | 0 | 0 | 8% / 10% / 82% |
| post, structural, cells | 1834.9 | 0.51 | 2678183 | 86302755 | 5194366 | 38736087 | 645 | 0 | 20% / 8% / 71% |
| post, plain, pair budgets only | 2404.8 | 0.67 | 3553820 | 252214550 | 7481731 | 39122950 | 0 | 0 | 4% / 11% / 84% |
| pre, plain, pair budgets only | 2395.6 | 0.67 | 3094413 | 253027005 | 6408062 | 39122950 | 0 | 0 | 4% / 11% / 84% |
| pre+post, plain, cells | 1856.0 | 0.52 | 2514708 | 102329831 | 4904007 | 78245900 | 0 | 0 | 13% / 10% / 77% |
| pre+post, structural, cells | 2063.1 | 0.58 | 1833800 | 80719534 | 3401759 | 76382381 | 1138 | 0 | 35% / 7% / 58% |
| post, plain, cells, adaptive | 2416.7 | 0.68 | 3581865 | 123638455 | 7583333 | 38600190 | 0 | 399 | 6% / 21% / 73% |

**dataset ptb: 100 queries, 16071 verified pairs, 6903 results, index build 56.7 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 8079.0 | 1.00 | 4967932 | 781439294 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 5560.7 | 0.69 | 4967932 | 781439294 | 32353893 | 0 | 0 | 0 | 0% / 8% / 92% |
| post, plain, cells = **topdiff-sed** | 2851.9 | 0.35 | 2384170 | 208516934 | 11126652 | 78409992 | 0 | 0 | 8% / 8% / 84% |
| post, structural, cells | 3037.1 | 0.38 | 2173452 | 187467485 | 9955139 | 78157283 | 106 | 0 | 19% / 7% / 74% |
| post, plain, pair budgets only | 4720.4 | 0.58 | 2762129 | 631638834 | 12871255 | 78409992 | 0 | 0 | 4% / 9% / 88% |
| pre, plain, pair budgets only | 4726.1 | 0.58 | 2534809 | 627322709 | 11166981 | 78409992 | 0 | 0 | 4% / 9% / 87% |
| pre+post, plain, cells | 2873.5 | 0.36 | 2063945 | 203729091 | 8970860 | 156819984 | 0 | 0 | 13% / 9% / 78% |
| pre+post, structural, cells | 3472.5 | 0.43 | 1752873 | 180274237 | 7183317 | 155192013 | 276 | 0 | 34% / 7% / 60% |
| post, plain, cells, adaptive | 4096.1 | 0.51 | 2770399 | 260380447 | 12933264 | 78148752 | 0 | 56 | 6% / 21% / 73% |

**dataset rna: 100 queries, 27536 verified pairs, 27525 results, index build 26.3 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 136.2 | 1.00 | 526016 | 7862758 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 86.2 | 0.63 | 526016 | 7862758 | 1177369 | 0 | 0 | 0 | 0% / 18% / 80% |
| post, plain, cells = **topdiff-sed** | 65.0 | 0.48 | 270350 | 1749033 | 499978 | 3226788 | 0 | 0 | 31% / 18% / 48% |
| post, structural, cells | 71.5 | 0.52 | 264651 | 1713345 | 488587 | 3226730 | 1 | 0 | 40% / 16% / 42% |
| post, plain, pair budgets only | 93.9 | 0.69 | 314361 | 7226686 | 600630 | 3226788 | 0 | 0 | 17% / 17% / 64% |
| pre, plain, pair budgets only | 94.5 | 0.69 | 326338 | 7233385 | 597498 | 3226788 | 0 | 0 | 18% / 18% / 63% |
| pre+post, plain, cells | 77.1 | 0.57 | 238292 | 1714572 | 456354 | 6453576 | 0 | 0 | 43% / 17% / 39% |
| pre+post, structural, cells | 92.4 | 0.68 | 236793 | 1683084 | 452175 | 6452610 | 7 | 0 | 53% / 13% / 32% |
| post, plain, cells, adaptive | 88.2 | 0.65 | 526016 | 7862758 | 1177369 | 0 | 0 | 27536 | 0% / 19% / 79% |

**dataset dblp: 100 queries, 134790 verified pairs, 134598 results, index build 191.6 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 1670.0 | 1.00 | 7712390 | 89488391 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 981.6 | 0.59 | 7712390 | 89488391 | 29804079 | 0 | 0 | 0 | 0% / 27% / 72% |
| post, plain, cells = **topdiff-sed** | 481.5 | 0.29 | 1795815 | 7863301 | 3923608 | 67221644 | 0 | 0 | 48% / 17% / 33% |
| post, structural, cells | 613.4 | 0.37 | 1795815 | 7863301 | 3923608 | 67221644 | 0 | 0 | 59% / 13% / 27% |
| post, plain, pair budgets only | 807.7 | 0.48 | 1834719 | 66169133 | 4475321 | 67221644 | 0 | 0 | 24% / 25% / 51% |
| pre, plain, pair budgets only | 825.3 | 0.49 | 1834812 | 66169434 | 4472323 | 67221644 | 0 | 0 | 24% / 25% / 50% |
| pre+post, plain, cells | 670.4 | 0.40 | 1739903 | 7769289 | 3779394 | 134443288 | 0 | 0 | 61% / 14% / 25% |
| pre+post, structural, cells | 955.9 | 0.57 | 1739829 | 7769139 | 3779248 | 134443288 | 0 | 0 | 71% / 10% / 18% |
| post, plain, cells, adaptive | 1027.6 | 0.62 | 7712390 | 89488391 | 29804079 | 0 | 0 | 134790 | 0% / 31% / 69% |

**dataset python: 100 queries, 140317 verified pairs, 140317 results, index build 282.7 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 2353.4 | 1.00 | 4050593 | 198407786 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 1723.1 | 0.73 | 4050593 | 198407786 | 16501606 | 0 | 0 | 0 | 0% / 16% / 83% |
| post, plain, cells = **topdiff-sed** | 1184.5 | 0.50 | 2686345 | 30985786 | 7439258 | 68117576 | 0 | 0 | 33% / 14% / 53% |
| post, structural, cells | 1286.9 | 0.55 | 2686345 | 30985786 | 7439258 | 68117576 | 0 | 0 | 40% / 12% / 47% |
| post, plain, pair budgets only | 1866.5 | 0.79 | 2686345 | 178386154 | 7935430 | 68117576 | 0 | 0 | 17% / 14% / 69% |
| pre, plain, pair budgets only | 1871.7 | 0.80 | 2666983 | 178366792 | 7916068 | 68117576 | 0 | 0 | 18% / 14% / 68% |
| pre+post, plain, cells | 1491.3 | 0.63 | 2666983 | 30966424 | 7419896 | 136235152 | 0 | 0 | 45% / 12% / 43% |
| pre+post, structural, cells | 1785.7 | 0.76 | 2666983 | 30966424 | 7419896 | 136235152 | 0 | 0 | 54% / 10% / 35% |
| post, plain, cells, adaptive | 1751.6 | 0.74 | 4050593 | 198407786 | 16501606 | 0 | 0 | 140317 | 0% / 17% / 82% |

**dataset treefam: 100 queries, 6198 verified pairs, 6182 results, index build 62.9 ms (same for all variants, not in the times below), best of 2 rounds**

| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| topdiff (foundation) | 7795.1 | 1.00 | 10499963 | 701363357 | - | - | - | - | - |
| topdiff-ws (workspace, node-count budgets) | 5160.1 | 0.66 | 10499963 | 701363357 | 50794702 | 0 | 0 | 0 | 0% / 12% / 88% |
| post, plain, cells = **topdiff-sed** | 1521.2 | 0.20 | 2814738 | 108293985 | 11876163 | 113862348 | 0 | 0 | 19% / 13% / 69% |
| post, structural, cells | 1860.0 | 0.24 | 2808808 | 107937225 | 11859753 | 113862348 | 0 | 0 | 34% / 10% / 55% |
| post, plain, pair budgets only | 3879.6 | 0.50 | 2869825 | 537178219 | 12304208 | 113862348 | 0 | 0 | 6% / 11% / 83% |
| pre, plain, pair budgets only | 3840.3 | 0.49 | 2938926 | 537690040 | 12415952 | 113862348 | 0 | 0 | 6% / 12% / 83% |
| pre+post, plain, cells | 1707.5 | 0.22 | 2664843 | 107440574 | 11186655 | 227724696 | 0 | 0 | 29% / 12% / 59% |
| pre+post, structural, cells | 2486.3 | 0.32 | 2626227 | 106904273 | 11026732 | 227724696 | 0 | 0 | 50% / 9% / 42% |
| post, plain, cells, adaptive | 2429.6 | 0.31 | 2869825 | 110146612 | 12304208 | 113862348 | 0 | 0 | 12% / 44% / 44% |

Reading the ablation:

* workspace + integer cells + narrower strip alone: 0.59x-0.73x;
* pair budgets alone remove 28-76 % of the subproblems but only 8-26 % of the DP cells
  (pair budgets shrink bands only through the left-path maximum, and the big subproblems near the
  root keep a budget close to `k`): 0.48x-0.80x, i.e. better than the workspace alone on
  sentiment, ptb, dblp and treefam and worse on rna and python;
* cell budgets + corridor remove 65-91 % of the DP cells: 0.20x-0.51x;
* preorder and postorder pair budgets are equally strong; using both gives 1-19 % fewer
  subproblems for twice the table cost: never faster;
* the structural restriction removes a further 10-18 % of the DP cells on sentiment and ptb, almost
  nothing elsewhere, and makes the tables roughly 1.5-2.5x more expensive (from the time split):
  equal (sentiment) or slower (the other five);
  it is also the only source of early exits (645 of 29109 pairs on sentiment, 106 on ptb): the
  plain postorder SED never exceeds `k` on a pair that the stronger sed-struct filter passed;
* `adaptive` skips the tables on rna, dblp and python (losing their benefit) and pays a second
  scan elsewhere: never the best.

### 5.2 End to end (`bench/run_bench.sh ... sed-struct`, wall time, one run each)

`EXTRA_ARGS="--verifier <v>"`. Wall-clock times of single runs on the loaded machine: treat
them as +-20 %. `verify ms` here includes building the postorder index of every verified data
tree (the engine does that lazily per pair; it is the same work for all verifiers and e.g. about
280 ms of the python numbers). Counters are sums over the 100 queries; `accepted` is 0 because
no upper-bound filter is involved; the filter-side counters do not depend on the verifier. Result
files were compared byte-wise with the reference files produced from this worktree before any
change.

| dataset | verifier | window | candidates | rejected | accepted | verified | results | filter ms | verify ms | total ms | subproblems | fd cells | sed cells | results vs reference |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| sentiment | topdiff | 883664 | 883664 | 854555 | 0 | 29109 | 10990 | 4768 | 4818 | 9588 | 4932697 | 303548294 | 0 | identical |
| sentiment | topdiff-ws | 883664 | 883664 | 854555 | 0 | 29109 | 10990 | 3915 | 2933 | 6849 | 4932697 | 303548294 | 0 | identical |
| sentiment | topdiff-sed | 883664 | 883664 | 854555 | 0 | 29109 | 10990 | 3467 | 1774 | 5242 | 3118168 | 105706092 | 39122950 | identical |
| ptb | topdiff | 355462 | 355462 | 339391 | 0 | 16071 | 6903 | 5108 | 10043 | 15152 | 4967932 | 781439294 | 0 | identical |
| ptb | topdiff-ws | 355462 | 355462 | 339391 | 0 | 16071 | 6903 | 3964 | 5675 | 9639 | 4967932 | 781439294 | 0 | identical |
| ptb | topdiff-sed | 355462 | 355462 | 339391 | 0 | 16071 | 6903 | 4991 | 3656 | 8648 | 2384170 | 208516934 | 78409992 | identical |
| rna | topdiff | 121691 | 121691 | 94155 | 0 | 27536 | 27525 | 47 | 239 | 286 | 526016 | 7862758 | 0 | identical |
| rna | topdiff-ws | 121691 | 121691 | 94155 | 0 | 27536 | 27525 | 47 | 177 | 224 | 526016 | 7862758 | 0 | identical |
| rna | topdiff-sed | 121691 | 121691 | 94155 | 0 | 27536 | 27525 | 38 | 110 | 148 | 270350 | 1749033 | 3226788 | identical |
| dblp | topdiff | 14671217 | 14671217 | 14536427 | 0 | 134790 | 134598 | 9281 | 2291 | 11585 | 7712390 | 89488391 | 0 | identical |
| dblp | topdiff-ws | 14671217 | 14671217 | 14536427 | 0 | 134790 | 134598 | 8938 | 1466 | 10418 | 7712390 | 89488391 | 0 | identical |
| dblp | topdiff-sed | 14671217 | 14671217 | 14536427 | 0 | 134790 | 134598 | 8740 | 769 | 9521 | 1795815 | 7863301 | 67221644 | identical |
| python | topdiff | 343544 | 343544 | 203227 | 0 | 140317 | 140317 | 147 | 2755 | 2907 | 4050593 | 198407786 | 0 | identical |
| python | topdiff-ws | 343544 | 343544 | 203227 | 0 | 140317 | 140317 | 139 | 1965 | 2108 | 4050593 | 198407786 | 0 | identical |
| python | topdiff-sed | 343544 | 343544 | 203227 | 0 | 140317 | 140317 | 145 | 1591 | 1741 | 2686345 | 30985786 | 68117576 | identical |
| treefam | topdiff | 50781 | 50781 | 44583 | 0 | 6198 | 6182 | 597 | 9293 | 9894 | 10499963 | 701363357 | 0 | identical |
| treefam | topdiff-ws | 50781 | 50781 | 44583 | 0 | 6198 | 6182 | 517 | 5101 | 5632 | 10499963 | 701363357 | 0 | identical |
| treefam | topdiff-sed | 50781 | 50781 | 44583 | 0 | 6198 | 6182 | 461 | 1414 | 1888 | 2814738 | 108293985 | 113862348 | identical |

## 6. Storage layout on 8 kB pages

The verifier adds no persistent structure. What it reads per tree is the postorder index
(`TopDiffIndex`): fixed-width `int32` arrays `label`, `size`, `depth`, `lch`, `kr_ancestor` (5 x 4
bytes per node) plus the keyroot list (4 bytes per keyroot). `lch` and `kr_ancestor` and the
keyroot list can be rebuilt from `size` in one pass, so a row needs only
`(tree_id, n, label[n], size[n], depth[n])` = 12 bytes per node: trees up to ~670 nodes fit one
8 kB page inline; larger ones (python median 339 fits, treefam 2636 does not) go to an overflow
chain / TOAST and are read sequentially, which is all the algorithm needs. The preorder string
used by the optional preorder tables is derived from `depth` and `size`
(`pre(x) = depth(x) + x + 1 - size(x)`), nothing extra is stored.

Everything else is per-backend working memory, sized by the largest pair: `td` + `fd` + two string
tables, about `4 * (n + 1) * (2k + 3)` `u16` cells (2.4 MB for a treefam pair with `k = 57`,
14 kB for a sentiment pair), plus 8 bytes per node for the corridor.

## 7. When it helps and when it does not

* Helps most when the forest DPs are large compared with the strip: big `k` relative to the tree
  size (ptb, sentiment) or large trees with many keyroot pairs (treefam: 0.20x). There the
  DP is 70-85 % of the remaining time and the tables 8-19 %.
* Near-duplicate pairs with small `k` (rna, dblp, python): the DP cells drop by 78-91 % as well,
  but the DP was small to begin with, so the two string tables become the largest or second
  largest item (31-48 % of the time). Still 0.29x-0.50x of the foundation.
* The pair budgets alone (the idea as first stated) are worth little: the cell budgets are what
  the tables should be used for.
* The structural restriction and the preorder tables reduce the work counters further but cost
  more time than they save with this scalar, cell-by-cell table code. A bit-parallel or diagonal
  SED that still yields the full band tables would change that trade-off, and would also help the
  small-`k` datasets where the tables dominate.
* The reusable workspace and integer cells alone give 0.59x-0.73x of the foundation time
  everywhere and are independent of the SED idea.
* Not examined: swissprot (not run: memory/time), other filters in front of the verifier
  (a weaker filter passes more non-results, for which the corridor is narrow or empty, so the
  gain should be larger; not measured), label-multiset bounds inside the subtree pair.
