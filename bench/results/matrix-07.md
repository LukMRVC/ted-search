# Configuration matrix (branch 07)

Produced by `RUNS=3 bench/run_matrix.sh <datasets> <out> sentiment,ptb,rna,dblp,python,treefam`
on an otherwise idle 4-core x86-64 container (15 GB RAM), release build, one
query thread. Method `sed-struct`, traversals `reversed-preorder` + `preorder`,
100 queries per dataset. All numbers are sums over the 100 queries; times are
the fastest of 3 passes and exclude index/filter build time.

Configurations:

| name | CLI switches |
|---|---|
| baseline | (none) |
| ub | `--ub-accept` |
| sedv | `--verifier topdiff-sed` |
| ub+sedv | `--ub-accept --verifier topdiff-sed` |
| ub+sedv+postings | ... `--source postings` |
| ub+sedv+segments | ... `--source segments` |
| ub+sedv+segments-mirror | ... `--source segments --segment-mirror` |
| ub+sedv+pivot | ... `--source pivot` |

Every configuration returned a result file byte-identical to the baseline one
on every dataset. swissprot was not run (memory).

### sentiment

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 10990 | 883664 | 0 | 29109 | 7084 | 1 | 3518 | 3565 | reference |
| ub | 10990 | 883664 | 6400 | 22709 | 6700 | 1 | 4104 | 2595 | yes |
| sedv | 10990 | 883664 | 0 | 29109 | 4843 | 1 | 3224 | 1618 | yes |
| ub+sedv | 10990 | 883664 | 6400 | 22709 | 5386 | 1 | 4101 | 1284 | yes |
| ub+sedv+postings | 10990 | 876839 | 6400 | 22709 | 5816 | 233 | 4254 | 1329 | yes |
| ub+sedv+segments | 10990 | 834949 | 6400 | 22709 | 5668 | 349 | 4038 | 1281 | yes |
| ub+sedv+segments-mirror | 10990 | 830313 | 6400 | 22709 | 6329 | 759 | 4217 | 1353 | yes |
| ub+sedv+pivot | 10990 | 869835 | 6400 | 22709 | 5657 | 18 | 4277 | 1362 | yes |

### ptb

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 6903 | 355462 | 0 | 16071 | 12670 | 0 | 4173 | 8496 | reference |
| ub | 6903 | 355462 | 4042 | 12029 | 11887 | 0 | 5414 | 6473 | yes |
| sedv | 6903 | 355462 | 0 | 16071 | 6908 | 0 | 3973 | 2934 | yes |
| ub+sedv | 6903 | 355462 | 4042 | 12029 | 7023 | 0 | 5068 | 1954 | yes |
| ub+sedv+postings | 6903 | 355322 | 4042 | 12029 | 6450 | 133 | 4520 | 1797 | yes |
| ub+sedv+segments | 6903 | 347862 | 4042 | 12029 | 6562 | 433 | 4405 | 1724 | yes |
| ub+sedv+segments-mirror | 6903 | 346145 | 4042 | 12029 | 7736 | 953 | 4909 | 1873 | yes |
| ub+sedv+pivot | 6903 | 353655 | 4042 | 12029 | 6751 | 58 | 4824 | 1868 | yes |

### rna

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 27525 | 121691 | 0 | 27536 | 203 | 0 | 33 | 169 | reference |
| ub | 27525 | 121691 | 27498 | 38 | 46 | 0 | 45 | 0 | yes |
| sedv | 27525 | 121691 | 0 | 27536 | 148 | 0 | 37 | 110 | yes |
| ub+sedv | 27525 | 121691 | 27498 | 38 | 74 | 0 | 73 | 0 | yes |
| ub+sedv+postings | 27525 | 116771 | 27498 | 38 | 73 | 7 | 65 | 0 | yes |
| ub+sedv+segments | 27525 | 70475 | 27498 | 38 | 43 | 6 | 36 | 0 | yes |
| ub+sedv+segments-mirror | 27525 | 61703 | 27498 | 38 | 74 | 17 | 57 | 0 | yes |
| ub+sedv+pivot | 27525 | 88992 | 27498 | 38 | 46 | 8 | 37 | 0 | yes |

### dblp

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 134598 | 14671217 | 0 | 134790 | 10554 | 13 | 8422 | 2118 | reference |
| ub | 134598 | 14671217 | 134598 | 192 | 8325 | 11 | 8308 | 5 | yes |
| sedv | 134598 | 14671217 | 0 | 134790 | 8811 | 10 | 8130 | 670 | yes |
| ub+sedv | 134598 | 14671217 | 134598 | 192 | 8749 | 11 | 8735 | 3 | yes |
| ub+sedv+postings | 134598 | 1421504 | 134598 | 192 | 1309 | 55 | 1250 | 3 | yes |
| ub+sedv+segments | 134598 | 2943251 | 134598 | 192 | 2637 | 736 | 1898 | 3 | yes |
| ub+sedv+segments-mirror | 134598 | 2712254 | 134598 | 192 | 3156 | 1402 | 1751 | 3 | yes |
| ub+sedv+pivot | 134598 | 14225550 | 134598 | 192 | 8373 | 129 | 8240 | 3 | yes |

### python

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 140317 | 343544 | 0 | 140317 | 2778 | 3 | 141 | 2634 | reference |
| ub | 140317 | 343544 | 140317 | 0 | 205 | 0 | 205 | 0 | yes |
| sedv | 140317 | 343544 | 0 | 140317 | 1280 | 4 | 115 | 1161 | yes |
| ub+sedv | 140317 | 343544 | 140317 | 0 | 208 | 0 | 207 | 0 | yes |
| ub+sedv+postings | 140317 | 140437 | 140317 | 0 | 183 | 7 | 176 | 0 | yes |
| ub+sedv+segments | 140317 | 259000 | 140317 | 0 | 220 | 16 | 204 | 0 | yes |
| ub+sedv+segments-mirror | 140317 | 140357 | 140317 | 0 | 305 | 35 | 270 | 0 | yes |
| ub+sedv+pivot | 140317 | 258960 | 140317 | 0 | 261 | 64 | 197 | 0 | yes |

### treefam

| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | 6182 | 50781 | 0 | 6198 | 7827 | 0 | 471 | 7356 | reference |
| ub | 6182 | 50781 | 6171 | 27 | 622 | 0 | 587 | 35 | yes |
| sedv | 6182 | 50781 | 0 | 6198 | 2030 | 0 | 499 | 1531 | yes |
| ub+sedv | 6182 | 50781 | 6171 | 27 | 569 | 0 | 565 | 4 | yes |
| ub+sedv+postings | 6182 | 50587 | 6171 | 27 | 611 | 23 | 584 | 4 | yes |
| ub+sedv+segments | 6182 | 48344 | 6171 | 27 | 680 | 147 | 529 | 4 | yes |
| ub+sedv+segments-mirror | 6182 | 48034 | 6171 | 27 | 849 | 317 | 527 | 4 | yes |
| ub+sedv+pivot | 6182 | 49380 | 6171 | 27 | 859 | 186 | 669 | 4 | yes |

## Reading

* `--ub-accept` removes almost all exact verifications wherever the filter is
  already precise (rna, dblp, python, treefam: 99.9-100 % of the results are
  accepted from the alignment); total time python 2778 -> 205 ms, treefam
  7827 -> 622 ms, rna 203 -> 46 ms. On sentiment/ptb it accepts 58 % of the
  results but its second pass over the survivors costs about as much filter
  time as it saves in verification.
* `--verifier topdiff-sed` cuts verification time to 0.21-0.65x of plain TopDiff
  (treefam 7356 -> 1531 ms, ptb 8496 -> 2934 ms, sentiment 3565 -> 1618 ms).
  It is what matters on sentiment/ptb, where most verified pairs are not results.
* Candidate sources only matter where the lower-bound filter dominates, i.e.
  dblp: postings 8749 -> 1309 ms (candidates 14.7 M -> 1.4 M), segments 2637 ms.
  Elsewhere they are neutral or slightly slower. None of them changes the
  number of verified pairs (sed-struct already rejects everything they prune).
* The pivot table prunes little (dblp 3 %, rna 27 %) and never pays for itself
  except marginally on rna.
