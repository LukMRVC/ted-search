# ub-accept 02: `sed-struct --verify` with and without `--ub-accept`

Branch `ccr-ec4eb686-rejza8-02-ub-accept`. Details and interpretation: `docs/ub-accept.md`.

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

