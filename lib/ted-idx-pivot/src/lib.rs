//! LAESA-style pivot table for threshold TED search.
//!
//! For pivots `p_1..p_m` the table stores, for every collection tree `T`,
//! `s_i(T) = min(d(T, p_i), C)` in one byte (`C <= 255` is the cap; a stored
//! `C` means "at least `C`"). `d` is either exact TED or the metric lower bound
//! `delta = max(SED(pre), SED(post))` (see [`PivotMetric`]). For a query
//! `(Q, k)`:
//!
//! * **reject** `T` if `|d(Q,p_i) - d(T,p_i)| > k` for some `i` (triangle
//!   inequality; with `delta` because `|delta(Q,p)-delta(T,p)| <= delta(Q,T) <= TED(Q,T)`);
//! * **accept** `T` (TED only) if `d(Q,p_i) + d(T,p_i) <= k` for some `i`.
//!
//! Capped values are handled as intervals: `d(T,p) in [s, s]` if `s < C`, else
//! `[C, inf)`; `d(Q,p) in [q, q]` if it was computed exactly (query side cap
//! `C + k`), else `[C+k+1, inf)`. The lower bound for `d(Q,T)` is the gap
//! between the intervals; this gives the per-pivot admissible byte range
//! `[lo_i, hi_i]` with `lo_i = min(max(q-k, 0), C)` and `hi_i = q + k` (exact
//! `q`) or `255` (capped `q`); see `docs/pivot-table.md` for the derivation.
//!
//! The collection may be split into `buckets` contiguous row ranges (the
//! collection is size sorted, so a bucket is a size range) with their own
//! pivots chosen among the bucket's trees; a row only stores distances to the
//! pivots of its own bucket and is only tested against those.
//!
//! Use [`PivotIndex::build`], then [`PivotIndex::source`] (a
//! [`CandidateSource`]) and optionally [`PivotIndex::accept_filter`] (a
//! [`PairFilter`] that only ever answers `Accept` or `Verify`; register it
//! BEFORE the lower-bound filter). Source and filter share the per-query pivot
//! distances.

mod metric;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use rayon::prelude::*;
use ted_search::{CandidateSource, Decision, PairFilter, QueryCtx, QueryFilter};
use tree_parsing::ParsedTree;

pub use metric::{sed_capped, traversals, PivotMetric, Rep};

/// Build parameters.
#[derive(Debug, Clone)]
pub struct PivotParams {
    /// Pivots per bucket (= bytes per row).
    pub m: usize,
    pub metric: PivotMetric,
    /// Cap `C` of stored distances (`1..=255`).
    pub cap: u8,
    /// Number of size buckets with their own pivots (1 = global pivots).
    pub buckets: usize,
    /// Threshold the pivot selection optimises for (the workload's typical k).
    pub select_k: usize,
    /// Sampled (tree, tree-in-its-size-window) pairs per bucket for selection.
    pub sample_pairs: usize,
    /// Random pivot candidates per bucket for the greedy selection.
    pub candidates: usize,
    /// Rows per block summary (zone map).
    pub block_rows: usize,
    pub seed: u64,
}

impl Default for PivotParams {
    fn default() -> Self {
        Self {
            m: 16,
            metric: PivotMetric::Sed,
            cap: 255,
            buckets: 1,
            select_k: 10,
            sample_pairs: 1000,
            candidates: 48,
            block_rows: 256,
            seed: 0x5eed,
        }
    }
}

struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Lower bound on `d(a,b)` from two values stored with cap `c`.
#[inline]
fn lb_stored(x: u8, y: u8, c: u8) -> u32 {
    let mut lb = 0i32;
    if y < c {
        lb = lb.max(x as i32 - y as i32);
    }
    if x < c {
        lb = lb.max(y as i32 - x as i32);
    }
    lb as u32
}

struct Bucket {
    rows: Range<usize>,
    /// Tree ids of the pivots (positions in the collection).
    pivots: Vec<u32>,
    reps: Vec<Rep>,
    /// Indices into `PivotIndex::blocks`.
    blocks: Range<usize>,
}

/// Selection diagnostics of one bucket.
#[derive(Debug, Clone)]
pub struct BucketReport {
    pub rows: Range<usize>,
    pub pivots: Vec<u32>,
    pub sample_pairs: usize,
    /// Fraction of sampled within-window pairs whose pivot lower bound exceeds
    /// `select_k` with the chosen pivots.
    pub sampled_pruned: f64,
}

/// The built pivot table. See the crate docs.
pub struct PivotIndex {
    params: PivotParams,
    m: usize,
    /// Row-major, `m` bytes per tree, collection order.
    table: Vec<u8>,
    buckets: Vec<Bucket>,
    bucket_starts: Vec<usize>,
    blocks: Vec<Range<usize>>,
    /// `blocks.len() * m` per-pivot minima / maxima of the stored bytes.
    block_min: Vec<u8>,
    block_max: Vec<u8>,
    pub reports: Vec<BucketReport>,
    pub build_ms: f64,
    cache: RefCell<QueryCache>,
    pub blocks_scanned: Cell<u64>,
    pub blocks_skipped: Cell<u64>,
}

#[derive(Default)]
struct QueryCache {
    key: Option<(usize, usize, usize)>,
    rep: Option<Rep>,
    /// Per bucket: query distances to its pivots, cap `C + k`.
    dists: Vec<Option<Rc<Vec<u32>>>>,
}

impl PivotIndex {
    /// Builds the table (parallel with rayon). `trees` must be the size-sorted
    /// collection the engine is built over.
    pub fn build(trees: &[ParsedTree], params: PivotParams) -> Self {
        let start = Instant::now();
        assert!(params.cap >= 1, "cap must be >= 1");
        let n = trees.len();
        let m = params.m.max(1);
        let c = params.cap;
        let sizes: Vec<usize> = trees.iter().map(|t| t.count()).collect();
        let nb = params.buckets.clamp(1, n.max(1));
        let bucket_ranges: Vec<Range<usize>> =
            (0..nb).map(|j| j * n / nb..(j + 1) * n / nb).collect();

        // ---- pivot selection, per bucket ----
        let mut buckets = Vec::with_capacity(nb);
        let mut reports = Vec::with_capacity(nb);
        for (j, rows) in bucket_ranges.iter().enumerate() {
            let (pivots, rep) = if rows.is_empty() {
                (Vec::new(), None)
            } else {
                let (p, r) = select_pivots(trees, &sizes, rows.clone(), &params, m, j);
                (p, Some(r))
            };
            let reps: Vec<Rep> = pivots
                .par_iter()
                .map(|&p| Rep::new(&trees[p as usize], params.metric))
                .collect();
            if let Some(r) = rep {
                reports.push(r);
            }
            buckets.push(Bucket { rows: rows.clone(), pivots, reps, blocks: 0..0 });
        }

        // ---- table ----
        let mut table = vec![0u8; n * m];
        let row_bucket: Vec<usize> = bucket_ranges
            .iter()
            .enumerate()
            .flat_map(|(j, r)| std::iter::repeat_n(j, r.len()))
            .collect();
        table.par_chunks_mut(m).enumerate().for_each(|(r, row)| {
            let b = &buckets[row_bucket[r]];
            let rep = Rep::new(&trees[r], params.metric);
            for (i, slot) in row.iter_mut().enumerate() {
                *slot = rep.dist(&b.reps[i], c as u32).min(c as u32) as u8;
            }
        });

        // ---- block summaries (blocks never straddle buckets) ----
        let br = params.block_rows.max(1);
        let mut blocks = Vec::new();
        for b in buckets.iter_mut() {
            let first = blocks.len();
            let mut s = b.rows.start;
            while s < b.rows.end {
                let e = (s + br).min(b.rows.end);
                blocks.push(s..e);
                s = e;
            }
            b.blocks = first..blocks.len();
        }
        let mut block_min = vec![u8::MAX; blocks.len() * m];
        let mut block_max = vec![0u8; blocks.len() * m];
        for (bi, rows) in blocks.iter().enumerate() {
            for r in rows.clone() {
                for i in 0..m {
                    let v = table[r * m + i];
                    block_min[bi * m + i] = block_min[bi * m + i].min(v);
                    block_max[bi * m + i] = block_max[bi * m + i].max(v);
                }
            }
        }

        let bucket_starts = buckets.iter().map(|b| b.rows.start).collect();
        PivotIndex {
            params,
            m,
            table,
            buckets,
            bucket_starts,
            blocks,
            block_min,
            block_max,
            reports,
            build_ms: start.elapsed().as_secs_f64() * 1e3,
            cache: RefCell::new(QueryCache::default()),
            blocks_scanned: Cell::new(0),
            blocks_skipped: Cell::new(0),
        }
    }

    pub fn params(&self) -> &PivotParams {
        &self.params
    }

    /// Stored (capped) distance of row `tree` to pivot slot `i` of its bucket.
    pub fn stored(&self, tree: usize, i: usize) -> u8 {
        self.table[tree * self.m + i]
    }

    /// Bytes of the table proper (without summaries).
    pub fn table_bytes(&self) -> usize {
        self.table.len()
    }

    pub fn bucket_of(&self, row: usize) -> usize {
        self.bucket_starts.partition_point(|&s| s <= row).saturating_sub(1)
    }

    /// Ids of the pivots of `bucket`.
    pub fn pivots(&self, bucket: usize) -> &[u32] {
        &self.buckets[bucket].pivots
    }

    pub fn num_buckets(&self) -> usize {
        self.buckets.len()
    }

    /// Query distances (cap `C + k`, i.e. `> C + k` is reported as `C + k + 1`)
    /// to the pivots of `bucket`, computed once per query and shared by the
    /// source and the accept filter.
    fn query_dists(&self, ctx: &QueryCtx, bucket: usize) -> Rc<Vec<u32>> {
        let mut cache = self.cache.borrow_mut();
        let key = (ctx.id, ctx.k, ctx.tree as *const ParsedTree as usize);
        if cache.key != Some(key) {
            cache.key = Some(key);
            cache.rep = None;
            cache.dists.clear();
            cache.dists.resize(self.buckets.len(), None);
        }
        if let Some(d) = &cache.dists[bucket] {
            return d.clone();
        }
        if cache.rep.is_none() {
            cache.rep = Some(match self.params.metric {
                PivotMetric::Ted => Rep::Ted(ctx.topdiff().clone()),
                PivotMetric::Sed => Rep::new(ctx.tree, PivotMetric::Sed),
            });
        }
        let qcap = self.params.cap as u32 + ctx.k.min(1 << 20) as u32;
        let rep = cache.rep.as_ref().unwrap();
        let d: Rc<Vec<u32>> =
            Rc::new(self.buckets[bucket].reps.iter().map(|p| rep.dist(p, qcap)).collect());
        cache.dists[bucket] = Some(d.clone());
        d
    }

    /// Per-pivot admissible byte ranges `[lo, lo + width]` for one bucket.
    fn ranges(&self, q: &[u32], k: usize, lo: &mut Vec<u8>, width: &mut Vec<u8>) {
        let c = self.params.cap as u32;
        let k = k.min(1 << 20) as u32;
        let qcap = c + k;
        lo.clear();
        width.clear();
        for &qi in q {
            let l = qi.saturating_sub(k).min(c);
            let h = if qi <= qcap { (qi + k).min(255) } else { 255 };
            lo.push(l as u8);
            width.push((h - l) as u8);
        }
    }

    /// Ids of window rows that survive the pivot test, ascending.
    pub fn candidates(&self, ctx: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        if window.is_empty() {
            return;
        }
        let m = self.m;
        let (mut lo, mut width) = (Vec::with_capacity(m), Vec::with_capacity(m));
        let (mut scanned, mut skipped) = (0u64, 0u64);
        for bj in self.bucket_of(window.start)..=self.bucket_of(window.end - 1) {
            let b = &self.buckets[bj];
            let q = self.query_dists(ctx, bj);
            self.ranges(&q, ctx.k, &mut lo, &mut width);
            for bi in b.blocks.clone() {
                let rows = &self.blocks[bi];
                let (s, e) = (rows.start.max(window.start), rows.end.min(window.end));
                if s >= e {
                    continue;
                }
                let (bmin, bmax) = (&self.block_min[bi * m..][..m], &self.block_max[bi * m..][..m]);
                if (0..m).any(|i| bmax[i] < lo[i] || bmin[i] > lo[i] + width[i]) {
                    skipped += 1;
                    continue;
                }
                scanned += 1;
                for (r, row) in self.table[s * m..e * m].chunks_exact(m).enumerate() {
                    if row_ok(row, &lo, &width) {
                        out.push((s + r) as u32);
                    }
                }
            }
        }
        self.blocks_scanned.set(self.blocks_scanned.get() + scanned);
        self.blocks_skipped.set(self.blocks_skipped.get() + skipped);
    }

    /// `true` iff some pivot proves `TED(Q, tree) <= k` (TED metric only).
    fn accepts(&self, q: &[u32], k: usize, tree: usize) -> bool {
        let c = self.params.cap;
        let row = &self.table[tree * self.m..][..self.m];
        row.iter().zip(q).any(|(&s, &qi)| s < c && (qi as usize) + (s as usize) <= k)
    }

    /// The candidate source over this table.
    pub fn source(self: &Rc<Self>) -> PivotSource {
        PivotSource(self.clone())
    }

    /// The accept filter (`None` for the SED metric, which cannot prove
    /// membership).
    pub fn accept_filter(self: &Rc<Self>) -> Option<PivotAccept> {
        (self.params.metric == PivotMetric::Ted).then(|| PivotAccept(self.clone()))
    }
}

/// `lo[i] <= row[i] <= lo[i] + width[i]` for all `i`, branch-free.
#[inline]
fn row_ok(row: &[u8], lo: &[u8], width: &[u8]) -> bool {
    let mut ok = true;
    for ((&s, &l), &w) in row.iter().zip(lo).zip(width) {
        ok &= s.wrapping_sub(l) <= w;
    }
    ok
}

fn select_pivots(
    trees: &[ParsedTree],
    sizes: &[usize],
    rows: Range<usize>,
    p: &PivotParams,
    m: usize,
    bucket: usize,
) -> (Vec<u32>, BucketReport) {
    let mut rng = SplitMix(p.seed ^ (bucket as u64).wrapping_mul(0x9e3779b97f4a7c15));
    let k = p.select_k;
    let c = p.cap;
    // sampled pairs (a in bucket, b anywhere in a's size window)
    let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(p.sample_pairs);
    for _ in 0..p.sample_pairs {
        let a = rows.start + rng.below(rows.len());
        let lo = sizes.partition_point(|&s| s + k < sizes[a]);
        let hi = sizes.partition_point(|&s| s <= sizes[a] + k);
        let b = lo + rng.below(hi - lo);
        if a != b {
            pairs.push((a as u32, b as u32));
        }
    }
    let mut objs: Vec<u32> = pairs.iter().flat_map(|&(a, b)| [a, b]).collect();
    objs.sort_unstable();
    objs.dedup();
    let pos = |id: u32| objs.binary_search(&id).unwrap();
    let pair_pos: Vec<(usize, usize)> = pairs.iter().map(|&(a, b)| (pos(a), pos(b))).collect();

    // pivot candidates: random distinct rows of the bucket
    let nc = p.candidates.max(m).min(rows.len());
    let mut cands: Vec<u32> = Vec::with_capacity(nc);
    if nc == rows.len() {
        cands.extend(rows.start as u32..rows.end as u32);
    } else {
        while cands.len() < nc {
            let r = (rows.start + rng.below(rows.len())) as u32;
            if !cands.contains(&r) {
                cands.push(r);
            }
        }
    }

    // distances candidate x sample object (stored-capped bytes)
    let obj_reps: Vec<Rep> =
        objs.par_iter().map(|&o| Rep::new(&trees[o as usize], p.metric)).collect();
    let dist: Vec<Vec<u8>> = cands
        .par_iter()
        .map(|&cand| {
            let cr = Rep::new(&trees[cand as usize], p.metric);
            obj_reps.iter().map(|o| cr.dist(o, c as u32).min(c as u32) as u8).collect()
        })
        .collect();

    // greedy: maximise #pairs with lb > k, tie-break by sum of min(lb, k+1)
    let mut cur = vec![0u32; pair_pos.len()];
    let mut chosen: Vec<usize> = Vec::with_capacity(m);
    for _ in 0..m.min(cands.len()) {
        let best = (0..cands.len())
            .into_par_iter()
            .filter(|ci| !chosen.contains(ci))
            .map(|ci| {
                let d = &dist[ci];
                let (mut gain, mut score) = (0usize, 0u64);
                for (pi, &(a, b)) in pair_pos.iter().enumerate() {
                    let v = cur[pi].max(lb_stored(d[a], d[b], c));
                    gain += (v > k as u32) as usize;
                    score += v.min(k as u32 + 1) as u64;
                }
                ((gain, score, usize::MAX - ci), ci)
            })
            .max()
            .map(|(_, ci)| ci)
            .unwrap();
        chosen.push(best);
        for (pi, &(a, b)) in pair_pos.iter().enumerate() {
            cur[pi] = cur[pi].max(lb_stored(dist[best][a], dist[best][b], c));
        }
    }
    // fill up (bucket smaller than m): repeat pivots, rows stay fixed width
    let mut pivots: Vec<u32> = chosen.iter().map(|&ci| cands[ci]).collect();
    let mut i = 0;
    while pivots.len() < m {
        pivots.push(pivots[i]);
        i += 1;
    }
    let pruned = cur.iter().filter(|&&v| v > k as u32).count();
    let report = BucketReport {
        rows,
        pivots: pivots.clone(),
        sample_pairs: pair_pos.len(),
        sampled_pruned: pruned as f64 / pair_pos.len().max(1) as f64,
    };
    (pivots, report)
}

/// [`CandidateSource`] over a [`PivotIndex`].
pub struct PivotSource(Rc<PivotIndex>);

impl CandidateSource for PivotSource {
    fn name(&self) -> &str {
        match self.0.params.metric {
            PivotMetric::Ted => "pivot-ted",
            PivotMetric::Sed => "pivot-sed",
        }
    }

    fn candidates(&self, query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        self.0.candidates(query, window, out);
    }
}

/// Accept-only [`PairFilter`]: `Accept` if `d(Q,p) + d(T,p) <= k` for a pivot
/// with both distances known exactly, else `Verify`. Never rejects.
pub struct PivotAccept(Rc<PivotIndex>);

impl PairFilter for PivotAccept {
    fn name(&self) -> &str {
        "pivot-accept"
    }

    fn prepare<'s>(&'s self, _query: &QueryCtx) -> Box<dyn QueryFilter + 's> {
        Box::new(PivotAcceptQuery { idx: &self.0, bucket: usize::MAX, q: Rc::new(Vec::new()) })
    }
}

struct PivotAcceptQuery<'s> {
    idx: &'s PivotIndex,
    bucket: usize,
    q: Rc<Vec<u32>>,
}

impl QueryFilter for PivotAcceptQuery<'_> {
    fn decide(&mut self, query: &QueryCtx, tree_id: u32) -> Decision {
        let b = self.idx.bucket_of(tree_id as usize);
        if b != self.bucket {
            self.bucket = b;
            self.q = self.idx.query_dists(query, b);
        }
        if self.idx.accepts(&self.q, query.k, tree_id as usize) {
            Decision::Accept
        } else {
            Decision::Verify
        }
    }
}
