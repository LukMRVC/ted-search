#!/usr/bin/env bash
# Configuration matrix: runs the end-to-end pipeline (method sed-struct) with the
# features of the follow-up branches switched on one by one and combined, checks
# that every configuration returns exactly the baseline result set, and prints
# one table per dataset. See bench/README.md, section 10.
#
# Usage:
#   bench/run_matrix.sh <datasets_dir> <out_dir> [datasets] [configs]
#
#   datasets  comma-separated (default: sentiment,ptb,rna,dblp,python,treefam)
#   configs   comma-separated names from the list below (default: all)
#
# Environment:
#   RUNS         passes over the query file, fastest one is reported (default 3)
#   RUN_TIMEOUT  seconds per (dataset, config) run (default 1800, 0 = no limit)
set -euo pipefail

if [ $# -lt 2 ]; then
  sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DATASETS_DIR="$(cd "$1" && pwd)"
mkdir -p "$2"
OUT_DIR="$(cd "$2" && pwd)"
IFS=',' read -r -a DATASETS <<<"${3:-sentiment,ptb,rna,dblp,python,treefam}"
RUNS="${RUNS:-3}"
RUN_TIMEOUT="${RUN_TIMEOUT:-1800}"

# name|extra CLI arguments. "baseline" must stay first: it is the reference.
CONFIGS=(
  "baseline|"
  "ub|--ub-accept"
  "sedv|--verifier topdiff-sed"
  "ub+sedv|--ub-accept --verifier topdiff-sed"
  "ub+sedv+postings|--ub-accept --verifier topdiff-sed --source postings"
  "ub+sedv+segments|--ub-accept --verifier topdiff-sed --source segments"
  "ub+sedv+segments-mirror|--ub-accept --verifier topdiff-sed --source segments --segment-mirror"
  "ub+sedv+pivot|--ub-accept --verifier topdiff-sed --source pivot"
)
if [ -n "${4:-}" ]; then
  IFS=',' read -r -a WANT <<<"$4"
  SEL=()
  for c in "${CONFIGS[@]}"; do
    for w in "${WANT[@]}"; do [ "${c%%|*}" = "$w" ] && SEL+=("$c"); done
  done
  CONFIGS=("${SEL[@]}")
fi

(cd "$ROOT" && cargo build --release -p ted-search-cli >&2)
CLI="$ROOT/target/release/ted-search-cli"

SUMMARY="$OUT_DIR/matrix.md"
: >"$SUMMARY"
for ds in "${DATASETS[@]}"; do
  trees="$DATASETS_DIR/$ds/trees_sorted.bracket"
  queries="$DATASETS_DIR/$ds/query.csv"
  [ -f "$trees" ] && [ -f "$queries" ] || { echo "skip $ds (files missing)" >&2; continue; }
  {
    echo "### $ds"
    echo
    echo "| config | results | candidates | accepted | verified | total ms | candidates ms | filter ms | verify ms | same results |"
    echo "|---|---:|---:|---:|---:|---:|---:|---:|---:|---|"
  } >>"$SUMMARY"
  ref=""
  for c in "${CONFIGS[@]}"; do
    name="${c%%|*}"
    args="${c#*|}"
    dir="$OUT_DIR/$ds/$name"
    mkdir -p "$dir"
    echo ">> $ds / $name" >&2
    # shellcheck disable=SC2086
    cmd=("$CLI" --verify --runs "$RUNS" --dataset "$trees" --queries "$queries"
      --stats "$dir/stats.csv" -o "$dir"
      --sed-traversal-first reversed-preorder --sed-traversal-second preorder $args sed-struct)
    rc=0
    if [ "$RUN_TIMEOUT" != "0" ]; then
      timeout "$RUN_TIMEOUT" "${cmd[@]}" >"$dir/run.log" 2>&1 || rc=$?
    else
      "${cmd[@]}" >"$dir/run.log" 2>&1 || rc=$?
    fi
    if [ "$rc" != "0" ]; then
      echo "| $name | FAILED (exit $rc) | | | | | | | | |" >>"$SUMMARY"
      continue
    fi
    res="$(ls "$dir"/*_results.csv | head -1)"
    same="reference"
    if [ -z "$ref" ]; then
      ref="$res"
    elif cmp -s "$ref" "$res"; then
      same="yes"
    else
      same="**NO**"
    fi
    awk -F',' -v name="$name" -v same="$same" 'NR > 1 {
        cand += $7; acc += $9; ver += $10; res += $11; c += $12; f += $13; v += $14; t += $15
      } END {
        printf "| %s | %d | %d | %d | %d | %.0f | %.0f | %.0f | %.0f | %s |\n",
          name, res, cand, acc, ver, t / 1000, c / 1000, f / 1000, v / 1000, same
      }' "$dir/stats.csv" >>"$SUMMARY"
  done
  echo >>"$SUMMARY"
done

cat "$SUMMARY"
if grep -q 'NO\*\*\|FAILED' "$SUMMARY"; then
  echo "At least one configuration failed or returned a different result set." >&2
  exit 2
fi
