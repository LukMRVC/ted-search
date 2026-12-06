# Reproduction usage

## PostgreSQL extension

Located here: https://github.com/LukMRVC/tree_similarity_extension

## Prerequisites
- CMake v3.7
- Cargo + Rust > 1.94
- Zstd
- Git with SSH
- WGET
- sha256sum
- tar
- Jupyter
- Python >= 3.12

1. Clone this repository 
2. Run `prepare_repo.sh` bash script.
3. CD into `article` directory
4. Run `run_experiments.sh` bash script, using `bash run_experiments.sh`. This takes time.
5. Create python Venv and install requirements.txt
6. Open up `graphs.ipynb` to visualize the experimantal results



# TED CLI Usage

This repository currently contains one CLI package in the workspace:

- `ted-search-cli` (tree search CLI)

## tree-search-cli (`ted-search-cli`)

Run from repository root:

```bash
cargo run -p ted-search-cli -- --help
```

Usage:

```text
ted-search-cli [OPTIONS] --dataset <DATASET> --queries <QUERIES> <METHOD>
```

Required arguments:

- `--dataset`, `-d`: path to dataset file
- `--queries`, `-q`: path to query CSV (`<threshold>;<tree>` format)
- `<METHOD>`: lower bound method, one of:
  - `lblint`
  - `sed`
  - `sed-exact`
  - `sed-struct`
  - `structural`
  - `bib`
  - `none` (no lower bound; only with `--verify`, verifies the whole size window)

Optional arguments:

- `--runs`, `-r`: run count for repeated benchmarking (default `1`)
- `--delimiter`: query CSV delimiter (default `;`)
- `--sed-traversal-first`: first traversal for `sed`, `sed-exact`, and `sed-struct` (default `preorder`)
- `--sed-traversal-second`: second traversal for `sed`, `sed-exact`, and `sed-struct` (default `postorder`)
- `--output`, `-o`: existing directory; writes `<Method>_candidates.csv` (`query,tree` per line)
- `--formatted`, `-f`: machine readable output
- `--verify`: end-to-end mode, see below
- `--stats <file.csv>`: with `--verify`, one CSV row per query
- `--prebuild-verify-index`: with `--verify`, build the verification index of all data trees up front (faster, needs much more memory; default is lazy per verified pair)

Traversal option values:

- `preorder`
- `postorder`
- `reversed-preorder`
- `reversed-postorder`

Example:

```bash
cargo run -p ted-search-cli -- \
  --dataset article/datasets/labels-10/collection.csv \
  --queries article/datasets/labels-10/query.csv \
  --runs 3 \
  --delimiter ';' \
  --sed-traversal-first preorder \
  --sed-traversal-second reversed-postorder \
  sed-struct
```

### End-to-end mode (`--verify`)

Without `--verify` the CLI only runs the lower-bound filter and reports
candidates (a superset of the true results). With `--verify` it answers the
queries completely, single-threaded: size window `[|Q|-k, |Q|+k]` -> lower-bound
filter -> exact bounded tree edit distance (`lib/ted-verify`). The output is the
exact result set (`<Method>_results.csv` with `--output`). The index/filter
preprocessing is timed separately and is not part of the query time.

```bash
cargo run --release -p ted-search-cli -- --verify \
  --dataset article/datasets/sentiment/trees_sorted.bracket \
  --queries article/datasets/sentiment/query.csv \
  --stats /tmp/sentiment-sed-struct.csv \
  --sed-traversal-first reversed-preorder --sed-traversal-second preorder \
  sed-struct
```

`--stats` columns: `dataset, method, query, k, query_size, window, candidates,
rejected, accepted, verified, results, cand_us, filter_us, verify_us, total_us`.
See `bench/README.md` for the benchmark script, and the rustdoc of
`lib/ted-search/src/engine.rs` for the `CandidateSource` / `PairFilter`
extension traits.

## tree-statistics-cli

`tree-statistics-cli` is not currently registered as a Cargo package in this workspace.

Current status:

- `bin/tree-statistics-cli/` exists but is empty.
- `cargo run -p tree-statistics-cli -- --help` fails because the package is not in `Cargo.toml` workspace members.

When the crate is added, document its usage here in the same style as `ted-search-cli`.
