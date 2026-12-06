# Baseline 01: end-to-end search (size window -> filter -> exact TED)

Branch `ccr-ec4eb686-rejza8-01-pipeline`, release build, single query thread, 100 queries per dataset, SED variants use `--sed-traversal-first reversed-preorder --sed-traversal-second preorder`. Times are sums over the 100 queries (ms) and exclude parsing and filter/index build. Machine: 4 cores shared with another build/test job, so treat timings as +-10%.

| dataset | method | queries | results | candidates (window) | verified | total ms | filter ms | verify ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| sentiment | none | 100 | 10990 | 883664 | 883664 | 145,765 | 2 | 145,763 |
| sentiment | lblint | 100 | 10990 | 883664 | 502728 | 84,365 | 172 | 84,187 |
| sentiment | sed | 100 | 10990 | 883664 | 134658 | 21,439 | 1,451 | 19,987 |
| sentiment | sed-struct | 100 | 10990 | 883664 | 29109 | 7,948 | 3,990 | 3,957 |
| sentiment | structural | 100 | 10990 | 883664 | 451398 | 75,181 | 837 | 74,343 |
| sentiment | bib | 100 | 10990 | 883664 | 883664 | 139,010 | 261 | 138,748 |
| ptb | none | 100 | 6903 | 355462 | 355462 | 202,273 | 1 | 202,272 |
| ptb | lblint | 100 | 6903 | 355462 | 242880 | 141,766 | 168 | 141,597 |
| ptb | sed | 100 | 6903 | 355462 | 31933 | 18,293 | 1,358 | 16,934 |
| ptb | sed-struct | 100 | 6903 | 355462 | 16071 | 11,945 | 3,797 | 8,148 |
| ptb | structural | 100 | 6903 | 355462 | 220663 | 134,232 | 813 | 133,418 |
| ptb | bib | 100 | 6903 | 355462 | 355462 | 214,920 | 290 | 214,629 |
| rna | none | 100 | 27525 | 121691 | 121691 | 760 | 0 | 759 |
| rna | lblint | 100 | 27525 | 121691 | 51735 | 268 | 10 | 258 |
| rna | sed | 100 | 27525 | 121691 | 27672 | 178 | 21 | 157 |
| rna | sed-struct | 100 | 27525 | 121691 | 27536 | 164 | 28 | 136 |
| rna | structural | 100 | 27525 | 121691 | 36667 | 231 | 26 | 205 |
| rna | bib | 100 | 27525 | 121691 | 117984 | 722 | 20 | 701 |
| dblp | none | 100 | 134598 | 14671217 | 14671217 | 224,029 | 35 | 223,982 |
| dblp | lblint | 100 | 134598 | 14671217 | 190446 | 4,787 | 2,127 | 2,648 |
| dblp | sed | 100 | 134598 | 14671217 | 134790 | 4,770 | 2,938 | 1,819 |
| dblp | sed-struct | 100 | 134598 | 14671217 | 134790 | 10,999 | 8,864 | 2,123 |
| dblp | structural | 100 | 134598 | 14671217 | 182035 | 10,337 | 7,672 | 2,652 |
| dblp | bib | 100 | 134598 | 14671217 | 13634774 | 205,744 | 2,609 | 203,122 |
| python | sed-struct | 100 | 140317 | 343544 | 140317 | 2,654 | 139 | 2,510 |
| treefam | sed-struct | 100 | 6182 | 50781 | 6198 | 8,844 | 530 | 8,314 |

Notes:
- `candidates` equals the size-window total because the default candidate source returns the whole window; `verified` is what the filter let through. `results` is the exact answer and is identical for all methods of a dataset (checked byte-for-byte on the per-query result files; `none` is the ground truth).
- `bib` uses DIVISOR 5 (as in `Algorithm::search`), which makes it almost useless as a filter here.
- python and treefam were run with `sed-struct` only (as requested). Other methods on those datasets and `none` were not run. swissprot was not attempted (1.2 GB file, ~100M nodes: memory and time).
- `none` on ptb took 202 s (limit used: 300 s per run).
- Filter build times (not in the table): sentiment sed-struct 24 ms, python sed-struct 6.4 s, treefam sed-struct 1.9 s.
- Verification uses the corrected TopDiff (see lib/ted-verify). The C++ oracle `query_validate`, which has the same upstream error-budget bug, reports only 10652 of these 10990 sentiment results as passed (338 missing, all confirmed to be true results by an independent Zhang-Shasha implementation).
