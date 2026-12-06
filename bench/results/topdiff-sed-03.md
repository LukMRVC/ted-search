# topdiff-sed (branch 03): verifier comparison

See docs/topdiff-sed-budget.md for the algorithm and the soundness argument.

All numbers: release build, single thread, 100 queries per dataset, pairs = what `sed-struct`
(reversed-preorder + preorder, as in `bench/run_bench.sh`) leaves for verification.

## 1. Back-to-back on the same pairs, same process (`verify_bench`)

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
`pair budgets only` = the idea as first stated; `adaptive` see docs section 3):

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

## 2. End to end (`bench/run_bench.sh ... sed-struct`, wall time, one run each)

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
