# End-to-end benchmark

`run_bench.sh` runs the complete pipeline of the Rust engine
(size window -> lower-bound filter -> exact TED verification, one thread) for
every (dataset, method) pair and prints one summary table. It also checks that
all methods of a dataset return exactly the same result set.

## 1. Get the datasets

Either run `prepare_repo.sh` from the repository root (it builds everything and
downloads + verifies + unpacks the datasets into `article/datasets/`), or fetch
the release tarball by hand:

```bash
wget https://github.com/LukMRVC/ted-search/releases/download/datasets-v1.0/datasets.tar.zst
wget https://github.com/LukMRVC/ted-search/releases/download/datasets-v1.0/datasets.tar.zst.sha256
sha256sum --check datasets.tar.zst.sha256
mkdir -p /path/to/datasets && tar --zstd -xf datasets.tar.zst -C /path/to/datasets
```

Every dataset is a directory holding `trees_sorted.bracket` (one tree per line in
bracket notation, sorted by size) and `query.csv` (`<tau>;<tree>` per line).
Do not commit the datasets (they are git-ignored under `article/`).

## 2. Run

```bash
bench/run_bench.sh <datasets_dir> <out_dir> [datasets] [methods]

# everything, all default methods (can take hours: `none` on big datasets)
bench/run_bench.sh article/datasets /tmp/bench

# a quick check
bench/run_bench.sh article/datasets /tmp/bench sentiment,rna lblint,sed-struct

# only the filtered methods on a large dataset, with a 10 minute limit per run
RUN_TIMEOUT=600 bench/run_bench.sh article/datasets /tmp/bench python sed-struct
```

* `datasets` and `methods` are comma separated; default datasets = every
  sub-directory with the two files above, default methods =
  `none,lblint,sed,sed-struct,structural,bib`.
* `RUN_TIMEOUT` (seconds, default 1800) limits one (dataset, method) run;
  `EXTRA_ARGS` is passed to the CLI (e.g. `EXTRA_ARGS="--runs 3"` keeps the
  fastest of 3 passes over the queries).
* The machine should be otherwise idle; the engine itself is single-threaded
  (the dataset is parsed in parallel, but parsing is not timed).

Output in `<out_dir>`:

| file | content |
|---|---|
| `summary.md`, `summary.tsv` | the table printed at the end |
| `agreement.txt` | per dataset, whether each method's result set equals the first one (script exits with status 2 if any differs) |
| `<dataset>/<method>/stats.csv` | one row per query |
| `<dataset>/<method>/<Method>_results.csv` | `query,tree` result pairs (tree = position in the size-sorted collection) |
| `<dataset>/<method>/run.log` | CLI output |

## 3. Reading the columns

Summary table (sums over the queries of a dataset):

| column | meaning |
|---|---|
| queries | number of queries |
| results | trees with TED <= tau, over all queries (identical for all methods) |
| candidates | trees that entered the filter chain = size window after the candidate source |
| verified | pairs on which exact TED was run (the filter's survivors); lower is better |
| total ms | wall time of all queries, excluding parsing and index/preprocessing build |
| filter ms | time of the pair-filter phase (including preprocessing of the query) |
| verify ms | time of the exact TED phase |

`stats.csv` has `dataset, method, query, k, query_size, window, candidates,
rejected, accepted, verified, results, cand_us, filter_us, verify_us,
total_us` per query: `window` = trees whose size is within `k` of the query,
`candidates` = what the candidate source returned (the whole window by default),
`rejected` = dropped by a filter, `accepted` = proven results without TED,
`verified` = TED runs; `candidates = rejected + accepted + verified`.
The build time of the filters is printed by the CLI (`build:` in `run.log`) and
never added to the per-query times.

The method `none` has no filter: it verifies the whole size window and is the
ground truth / baseline against which the other methods are compared.

## 4. Add a new method

*A new lower bound* (`LowerBoundMethod`): implement the trait in a new
`lib/ted-lb-<name>` crate, add it to the workspace, to `Algorithm` +
`AlgorithmType` (`lib/ted-search/src/lib.rs`, with a `From` impl and an
`into_filter` arm) and to `LowerBoundMethods` in
`bin/ted-search-cli/src/cli.rs` (enum variant, `Display` name, `algorithm()`
arm). Then `bench/run_bench.sh data out sentiment <name>` works.

*A new index or filter* (candidate source / pair filter that can accept):
implement `CandidateSource` and/or `PairFilter`
(`lib/ted-search/src/engine.rs`; the doc comments state the soundness contract),
register it in `bin/ted-search-cli/src/verify_mode.rs` on the
`SearchEngine::builder(...)` next to the existing `filter_boxed` call, and give
it a method name in `cli.rs`. Check soundness by running the new method and
`none` on `sentiment,rna` - `run_bench.sh` reports `DIFFERS` if results differ.

## 5. Upper-bound accept (`--ub-accept`)

`EXTRA_ARGS="--ub-accept" bench/run_bench.sh <datasets_dir> <out_dir> rna,treefam sed-struct`
runs the pipeline with the accept filter of `docs/ub-accept.md`: pairs for which
an edit mapping of cost <= tau can be read off the `sed-struct` alignment are
counted as `accepted` (stats.csv) and skip exact TED, so `verified` drops while
`results` must stay identical (compare the `*_results.csv` of a run without the
flag). `cargo run --release -p ted-ub-sed --example ub_eval -- <trees_sorted.bracket> <query.csv>`
prints the accept rate per strategy, the `UB - TED` distribution and the cost of
the filter for one dataset. Numbers: `bench/results/ub-accept-02.md`.

## 6. Choosing the exact verifier (`--verifier`)

`--verifier <topdiff|topdiff-ws|topdiff-sed>` (only with `--verify`, default `topdiff`) selects
the bounded-TED implementation used for the pairs the filter passes on; the result sets are
identical, only the verification work differs. `topdiff` is the foundation implementation,
`topdiff-ws` the same algorithm with a reusable workspace and integer cells, `topdiff-sed`
additionally derives error budgets from postorder string-edit-distance tables
(`docs/topdiff-sed-budget.md`). With the benchmark script:
`EXTRA_ARGS="--verifier topdiff-sed" bench/run_bench.sh <datasets_dir> <out_dir> sentiment,treefam sed-struct`.
Every run prints a line `verifier:<name> verify_subproblems:<n> verify_cells:<n> verify_sed_cells:<n>`
(in `run.log`) with the deterministic work counters of the verification phase. To compare the
verifiers back-to-back on the same verified pairs in one process (CPU time per variant, counters,
share of time spent in the string tables):
`cargo run --release -p ted-search --example verify_bench -- <datasets_dir>/<dataset> [rounds]`.

## 7. Pivot table candidate source (`--source pivot`)

`--source pivot` replaces the default candidate source (whole size window) by a
LAESA pivot table (`lib/ted-idx-pivot`, see `docs/pivot-table.md`); it only
applies with `--verify` and is combined with any method, e.g.
`EXTRA_ARGS="--source pivot --pivot-buckets 8" bench/run_bench.sh data out rna sed-struct`.
Options: `--pivots <m>` (pivots per bucket, default 16), `--pivot-metric sed|ted`
(default `sed` = max of preorder/postorder string edit distance, reject only;
`ted` = exact TED, also enables `--pivot-accept`, expensive to build on large
trees), `--pivot-cap <C>` (stored distances are capped at C <= 255),
`--pivot-accept` (accept pairs with d(Q,p)+d(T,p) <= k without TED; placed
before the lower-bound filter) and `--pivot-buckets <B>` (pivots chosen per
size bucket). The table build is printed on stderr (`pivot table: ...`) and is
not part of query time; the distances query->pivot are (candidates column).
`target/release/pivot-stats <dataset_dir> [sed|ted] [m] [buckets] [cap]` prints
the distance distributions and the fraction of the window pruned by pivots alone.

## 8. Segment index as candidate source (`--source segments`)

`--source segments` (with `--verify`) replaces the whole-window candidate
source by the segment (pigeonhole) index of `lib/ted-idx-segments`
(docs/struct-segments.md); the pair filter and the verifier run on its
candidates only. Through the bench script:
`EXTRA_ARGS="--source segments" bench/run_bench.sh <datasets_dir> <out_dir> dblp,python sed-struct`
(use a different `<out_dir>` than the baseline run and `cmp` the
`SEDStruct_results.csv` files; the `candidates` column is now what the index
returned). Options: `--segment-max-level <L>` (default 7: levels 0..=7, at
most 255 postings per tree, serves every `k <= 127`; larger `k` gets the whole
window), `--segment-mirror` (second index over the mirrored trees,
candidates intersected), `--segment-extra-levels <x>` (finer partitions),
`--segment-min-len <l>` (do not probe partitions with segments shorter than
`l`), and the ablation switches `--segment-no-count-filter` /
`--segment-no-payload-test`. `run.log` gets two extra lines:
`segments-index:` (entries, groups, bytes, build ms) and `segments-query:`
(window, candidates, fallback counts, probes, scanned postings, hash hits,
candidate-phase ms; sums over the queries).

## 9. Label posting lists as candidate source (`--source postings`)

`lib/ted-idx-postings` indexes every label with a posting list of
`(tree id, structural vector)` entries and returns only the trees of the size
window that satisfy enough probe nodes of the query (see
`docs/label-postings.md`). It is selected with `--source postings` (default
`window`) and `--posting-probes kplus1|2k|all` (default `kplus1`) and works
together with any filter, e.g. via `EXTRA_ARGS`:

```bash
EXTRA_ARGS="--source postings --posting-probes 2k" bench/run_bench.sh data out sentiment,rna sed-struct
```

The CLI prints the index size and build time, the share of queries answered by
the fallback (`|Q| <= k`: whole window) and the posting entries scanned per
query; the candidate counters appear in the usual `Counters:` line.

## 10. Configuration matrix (`run_matrix.sh`)

`bench/run_matrix.sh <datasets_dir> <out_dir> [datasets] [configs]` runs method
`sed-struct` end to end with the features of sections 5-9 switched on one by one
and combined (`baseline`, `ub`, `sedv`, `ub+sedv`, `ub+sedv+postings`,
`ub+sedv+segments`, `ub+sedv+segments-mirror`, `ub+sedv+pivot`), with the traversal
pair of the article experiments (`reversed-preorder`, `preorder`). For every
dataset it prints one table (results, candidates, accepted, verified, total /
candidates / filter / verify ms summed over the queries) and a column saying
whether the result file is byte-identical to the `baseline` one; it exits with
status 2 if any configuration fails or differs.

```bash
# everything (about 20 minutes on a 4-core machine; python needs ~6 GB of RAM)
bench/run_matrix.sh article/datasets /tmp/matrix

# two datasets, three configurations, fastest of 5 passes
RUNS=5 bench/run_matrix.sh article/datasets /tmp/matrix rna,dblp baseline,ub+sedv,ub+sedv+postings
```

Counters are deterministic; times are single-thread wall time of the fastest of
`RUNS` passes (default 3) and need an otherwise idle machine. Index/filter build
time is not part of query time (it is printed in each `run.log`). Recorded
numbers: `bench/results/matrix-07.md`.
