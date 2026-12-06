#!/usr/bin/env bash
# End-to-end benchmark: for every (dataset, method) run the Rust pipeline
# (size window -> lower-bound filter -> exact TED verification), single thread,
# and print one summary table. See bench/README.md.
#
# Usage:
#   bench/run_bench.sh <datasets_dir> <out_dir> [datasets] [methods]
#
#   datasets_dir  directory with one sub-directory per dataset, each holding
#                 trees_sorted.bracket and query.csv
#   out_dir       created if missing; per (dataset, method) it receives
#                 <out_dir>/<dataset>/<method>/{stats.csv,*_results.csv,run.log}
#                 and <out_dir>/summary.md
#   datasets      optional, comma-separated names (default: every dataset found)
#   methods       optional, comma-separated (default: none,lblint,sed,sed-struct,structural,bib)
#
# Environment:
#   RUN_TIMEOUT   seconds allowed for one (dataset, method) run (default 1800,
#                 0 = no limit). A timed-out run is reported as TIMEOUT.
#   EXTRA_ARGS    extra arguments passed to ted-search-cli (e.g. "--runs 3")
set -euo pipefail

if [ $# -lt 2 ]; then
  sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DATASETS_DIR="$(cd "$1" && pwd)"
mkdir -p "$2"
OUT_DIR="$(cd "$2" && pwd)"
IFS=',' read -r -a DATASETS <<<"${3:-}"
IFS=',' read -r -a METHODS <<<"${4:-none,lblint,sed,sed-struct,structural,bib}"
RUN_TIMEOUT="${RUN_TIMEOUT:-1800}"
EXTRA_ARGS="${EXTRA_ARGS:-}"

if [ -z "${DATASETS[*]:-}" ]; then
  DATASETS=()
  for d in "$DATASETS_DIR"/*/; do
    n="$(basename "$d")"
    if [ -f "$d/trees_sorted.bracket" ] && [ -f "$d/query.csv" ]; then DATASETS+=("$n"); fi
  done
fi

echo "Building release binary..." >&2
(cd "$ROOT" && cargo build --release -p ted-search-cli >&2)
BIN="$ROOT/target/release/ted-search-cli"

SUMMARY="$OUT_DIR/summary.tsv"
printf 'dataset\tmethod\tstatus\tqueries\tresults\tcandidates\tverified\ttotal_ms\tfilter_ms\tverify_ms\n' >"$SUMMARY"

# sum columns of a stats.csv -> tab separated summary row
summarize() {
  awk -F, 'NR>1 { q++; cand+=$7; ver+=$10; res+=$11; f+=$13; v+=$14; t+=$15 }
           END { printf "%d\t%d\t%d\t%d\t%.1f\t%.1f\t%.1f", q, res, cand, ver, t/1000, f/1000, v/1000 }' "$1"
}

for ds in "${DATASETS[@]}"; do
  dpath="$DATASETS_DIR/$ds"
  if [ ! -f "$dpath/trees_sorted.bracket" ] || [ ! -f "$dpath/query.csv" ]; then
    echo "skip $ds: missing trees_sorted.bracket or query.csv" >&2
    continue
  fi
  for m in "${METHODS[@]}"; do
    odir="$OUT_DIR/$ds/$m"
    mkdir -p "$odir"
    rm -f "$odir"/*_results.csv "$odir/stats.csv"
    echo "== $ds / $m" >&2
    set +e
    # shellcheck disable=SC2086
    timeout "$RUN_TIMEOUT" "$BIN" --verify --formatted \
      --dataset "$dpath/trees_sorted.bracket" --queries "$dpath/query.csv" \
      --stats "$odir/stats.csv" --output "$odir" \
      --sed-traversal-first reversed-preorder --sed-traversal-second preorder \
      $EXTRA_ARGS "$m" >"$odir/run.log" 2>&1
    rc=$?
    set -e
    if [ $rc -eq 0 ] && [ -s "$odir/stats.csv" ]; then
      printf '%s\t%s\tok\t%s\n' "$ds" "$m" "$(summarize "$odir/stats.csv")" >>"$SUMMARY"
    elif [ $rc -eq 124 ]; then
      printf '%s\t%s\tTIMEOUT\t-\t-\t-\t-\t-\t-\t-\n' "$ds" "$m" >>"$SUMMARY"
    else
      printf '%s\t%s\tFAILED(%s)\t-\t-\t-\t-\t-\t-\t-\n' "$ds" "$m" "$rc" >>"$SUMMARY"
    fi
  done
done

# Result-set agreement: all methods of a dataset must return identical sets.
AGREE="$OUT_DIR/agreement.txt"
: >"$AGREE"
for ds in "${DATASETS[@]}"; do
  ref=""; refm=""
  for m in "${METHODS[@]}"; do
    f="$(ls "$OUT_DIR/$ds/$m"/*_results.csv 2>/dev/null | head -n1 || true)"
    [ -n "$f" ] || continue
    if [ -z "$ref" ]; then ref="$f"; refm="$m"; continue; fi
    if cmp -s "$ref" "$f"; then
      echo "$ds: $m == $refm" >>"$AGREE"
    else
      echo "$ds: $m DIFFERS from $refm" >>"$AGREE"
    fi
  done
done

# Pretty table (markdown), also saved to summary.md
{
  echo "| dataset | method | status | queries | results | candidates | verified | total ms | filter ms | verify ms |"
  echo "|---|---|---|---:|---:|---:|---:|---:|---:|---:|"
  tail -n +2 "$SUMMARY" | awk -F'\t' '{ printf "|"; for (i=1;i<=NF;i++) printf " %s |", $i; printf "\n" }'
} | tee "$OUT_DIR/summary.md"
echo
echo "Result-set agreement (per dataset, vs first method that produced results):"
cat "$AGREE"
if grep -q DIFFERS "$AGREE"; then
  echo "WARNING: result sets differ, see $AGREE" >&2
  exit 2
fi
