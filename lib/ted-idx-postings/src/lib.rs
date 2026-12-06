//! Label posting lists with structural vectors, as a [`CandidateSource`].
//!
//! See `docs/label-postings.md` for the idea, the soundness argument and the
//! page layout. In short:
//!
//! * For a node `v` of a tree with `n` nodes, `vec(v) = (left, ancestors,
//!   following, descendants)` (node counts, they sum to `n-1`).
//! * For every label there is a posting list of `(tree id, vec)` entries,
//!   sorted by tree id. Tree ids are positions in the size-sorted collection,
//!   so the size window is a contiguous id range of every list.
//! * A query node `u` is *satisfied* in `T` if `T` has a node `w` with the same
//!   label and `L1(vec(u), vec(w)) <= k`. If `TED(Q, T) <= k`, at least `|Q|-k`
//!   query nodes are satisfied in `T`, hence at least `P-k` of any `P` distinct
//!   query nodes. The source probes `P` nodes and keeps trees with `>= P-k`
//!   satisfied probes.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use indextree::NodeEdge;
use rustc_hash::FxHashMap;
use ted_search::{CandidateSource, QueryCtx};
use tree_parsing::{LabelId, ParsedTree};

/// Which query nodes are probed (see [`PostingsSource`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProbeMode {
    /// `P = k+1` probes, threshold 1 (a tree is a candidate if any probe is satisfied).
    #[default]
    KPlus1,
    /// `P = min(|Q|, 2k+2)` probes, threshold `P-k`.
    TwoK,
    /// `P = |Q|` probes, threshold `|Q|-k`: the full structural lower bound.
    All,
}

impl ProbeMode {
    /// Number of probe nodes for a query with `nq > k` nodes.
    pub fn probes(self, nq: usize, k: usize) -> usize {
        match self {
            ProbeMode::KPlus1 => k + 1,
            ProbeMode::TwoK => nq.min(k.saturating_mul(2).saturating_add(2)),
            ProbeMode::All => nq,
        }
    }
}

/// Region vector `(left, ancestors, following, descendants)` of every node of
/// `tree`, in preorder, together with its label.
pub fn node_vectors(tree: &ParsedTree) -> Vec<(LabelId, [u32; 4])> {
    let n = tree.count();
    let mut out: Vec<(LabelId, [u32; 4])> = Vec::with_capacity(n);
    let Some(first) = tree.iter().next() else {
        return out;
    };
    let root = tree.get_node_id(first).expect("root");
    let mut stack: Vec<usize> = Vec::new();
    for edge in root.traverse(tree) {
        match edge {
            NodeEdge::Start(id) => {
                let p = out.len();
                let d = stack.len();
                // nodes before v in preorder = ancestors + left
                out.push((*tree.get(id).unwrap().get(), [(p - d) as u32, d as u32, 0, 0]));
                stack.push(p);
            }
            NodeEdge::End(_) => {
                let p = stack.pop().expect("balanced traversal");
                let s = out.len() - p; // subtree size
                out[p].1[3] = (s - 1) as u32;
                out[p].1[2] = (n - p - s) as u32;
            }
        }
    }
    out
}

#[inline]
fn clamp16(v: [u32; 4]) -> [u16; 4] {
    // Clamping is non-expanding (|min(a,c)-min(b,c)| <= |a-b|), so L1 on
    // clamped values never exceeds the true L1: still a superset.
    v.map(|x| x.min(u16::MAX as u32) as u16)
}

#[inline(always)]
fn l1_le(a: &[u16; 4], b: &[u16; 4], k: u32) -> bool {
    let mut s = 0u32;
    for i in 0..4 {
        s += (a[i] as i32 - b[i] as i32).unsigned_abs();
    }
    s <= k
}

#[derive(Default)]
struct PostingList {
    /// Tree ids, non-decreasing (several entries per tree if the label repeats).
    ids: Vec<u32>,
    /// Region vectors, parallel to `ids`.
    vecs: Vec<[u16; 4]>,
}

/// Size/build report of the index.
#[derive(Debug, Clone, Default)]
pub struct IndexStats {
    pub trees: usize,
    pub labels: usize,
    pub entries: usize,
    /// In-memory payload bytes of the posting lists (4 + 8 bytes per entry).
    pub memory_bytes: usize,
    /// Estimated bytes of the compressed page layout (see the doc): per tree
    /// run `tree id delta (varint) + run length (1 byte)`, per entry 4 varints.
    pub page_bytes_estimate: usize,
    pub build_ns: u64,
}

/// Work done by one query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProbeInfo {
    /// `|Q| <= k`: the whole window was returned.
    pub fallback: bool,
    pub probes: usize,
    pub threshold: usize,
    /// Posting entries read.
    pub scanned: u64,
    /// Entry-vs-probe L1 tests.
    pub tests: u64,
    /// Point lookups (binary searches) completing the count of surviving trees.
    pub lookups: u64,
    pub candidates: usize,
}

/// Cumulative counters over all queries answered.
#[derive(Debug, Clone, Copy, Default)]
pub struct Totals {
    pub queries: u64,
    pub fallbacks: u64,
    pub scanned: u64,
    pub tests: u64,
    pub lookups: u64,
    pub candidates: u64,
}

#[derive(Default)]
struct Counters {
    queries: AtomicU64,
    fallbacks: AtomicU64,
    scanned: AtomicU64,
    tests: AtomicU64,
    lookups: AtomicU64,
    candidates: AtomicU64,
}

/// The index. Build once with [`PostingsSource::build`].
pub struct PostingsSource {
    labels: FxHashMap<LabelId, u32>,
    lists: Vec<PostingList>,
    mode: ProbeMode,
    scan_all: bool,
    stats: IndexStats,
    counters: Counters,
}

fn varint_len(v: u32) -> usize {
    match v {
        0..=127 => 1,
        128..=16383 => 2,
        16384..=2097151 => 3,
        _ => 4,
    }
}

impl PostingsSource {
    /// Index a size-sorted collection (tree id = position).
    pub fn build(trees: &[ParsedTree], mode: ProbeMode) -> Self {
        let t0 = Instant::now();
        assert!(trees.len() <= u32::MAX as usize);
        let mut labels: FxHashMap<LabelId, u32> = FxHashMap::default();
        let mut lists: Vec<PostingList> = Vec::new();
        for (tid, tree) in trees.iter().enumerate() {
            for (label, v) in node_vectors(tree) {
                let li = *labels.entry(label).or_insert_with(|| {
                    lists.push(PostingList::default());
                    (lists.len() - 1) as u32
                });
                let l = &mut lists[li as usize];
                l.ids.push(tid as u32);
                l.vecs.push(clamp16(v));
            }
        }
        let mut entries = 0usize;
        let mut page = 0usize;
        for l in &mut lists {
            l.ids.shrink_to_fit();
            l.vecs.shrink_to_fit();
            entries += l.ids.len();
            let mut prev = 0u32;
            let mut i = 0;
            while i < l.ids.len() {
                let t = l.ids[i];
                page += varint_len(t - prev) + 1;
                prev = t;
                while i < l.ids.len() && l.ids[i] == t {
                    page += l.vecs[i].iter().map(|&x| varint_len(x as u32)).sum::<usize>();
                    i += 1;
                }
            }
        }
        let stats = IndexStats {
            trees: trees.len(),
            labels: lists.len(),
            entries,
            memory_bytes: entries * 12,
            page_bytes_estimate: page,
            build_ns: t0.elapsed().as_nanos() as u64,
        };
        Self { labels, lists, mode, scan_all: false, stats, counters: Counters::default() }
    }

    pub fn set_mode(&mut self, mode: ProbeMode) {
        self.mode = mode;
    }

    /// Scan the posting lists of ALL probes instead of completing the count of
    /// the `k+1`-probe survivors by point lookups (identical candidates).
    pub fn set_scan_all(&mut self, yes: bool) {
        self.scan_all = yes;
    }

    pub fn mode(&self) -> ProbeMode {
        self.mode
    }

    pub fn index_stats(&self) -> &IndexStats {
        &self.stats
    }

    pub fn totals(&self) -> Totals {
        let c = &self.counters;
        Totals {
            queries: c.queries.load(Ordering::Relaxed),
            fallbacks: c.fallbacks.load(Ordering::Relaxed),
            scanned: c.scanned.load(Ordering::Relaxed),
            tests: c.tests.load(Ordering::Relaxed),
            lookups: c.lookups.load(Ordering::Relaxed),
            candidates: c.candidates.load(Ordering::Relaxed),
        }
    }

    /// Candidates of `(tree, k)` inside `window`, ascending, into `out`
    /// (appended). `window` must be the size window `[|Q|-k, |Q|+k]` of the
    /// collection the index was built from.
    pub fn probe(&self, tree: &ParsedTree, k: usize, window: Range<usize>, out: &mut Vec<u32>) -> ProbeInfo {
        self.probe_with(tree, k, window, self.mode, out)
    }

    pub fn probe_with(
        &self,
        tree: &ParsedTree,
        k: usize,
        window: Range<usize>,
        mode: ProbeMode,
        out: &mut Vec<u32>,
    ) -> ProbeInfo {
        let start_len = out.len();
        let mut info = ProbeInfo::default();
        if window.is_empty() {
            return info;
        }
        let qv = node_vectors(tree);
        let nq = qv.len();
        if nq <= k {
            info.fallback = true;
            out.extend(window.start as u32..window.end as u32);
            info.candidates = window.len();
            return info;
        }
        let p = mode.probes(nq, k);
        let thr = p - k; // >= 1 because p >= k+1
        info.probes = p;
        info.threshold = thr;

        // posting-list range inside the window, once per distinct query label
        let (wlo, whi) = (window.start as u32, window.end as u32);
        let mut ranges: FxHashMap<LabelId, Option<(u32, usize, usize)>> = FxHashMap::default();
        for (label, _) in &qv {
            ranges.entry(*label).or_insert_with(|| {
                self.labels.get(label).map(|&li| {
                    let l = &self.lists[li as usize];
                    let lo = l.ids.partition_point(|&t| t < wlo);
                    let hi = l.ids.partition_point(|&t| t < whi);
                    (li, lo, hi)
                })
            });
        }
        // probe choice: nodes with the shortest ranges (ties: preorder)
        let mut order: Vec<(usize, usize)> = (0..nq)
            .map(|i| {
                let len = ranges[&qv[i].0].map_or(0, |(_, lo, hi)| hi - lo);
                (len, i)
            })
            .collect();
        // Hybrid evaluation for p > k+1 (default): scan only the k+1 shortest
        // probes (threshold 1: any tree satisfying P-k >= 1 of P probes
        // satisfies at least one of ANY k+1 of them), then complete the count
        // of each surviving tree by point lookups for the remaining probes.
        // `scan_all` instead scans the lists of all P probes (same result).
        let hybrid = !self.scan_all && p > k + 1;
        let scan_n = if hybrid { k + 1 } else { p };
        let scan_thr = if hybrid { 1 } else { thr };
        if hybrid {
            order.sort_unstable();
        } else if p < nq {
            order.select_nth_unstable(p - 1);
        }
        order.truncate(p);
        let probe_vec = |i: usize| clamp16(qv[i].1);
        // group scanned probes by list (a label may be probed by several nodes)
        let mut groups: FxHashMap<u32, (usize, usize, Vec<(usize, [u16; 4])>)> = FxHashMap::default();
        for (probe_no, &(len, i)) in order[..scan_n].iter().enumerate() {
            if len == 0 {
                continue; // never satisfied
            }
            let (li, lo, hi) = ranges[&qv[i].0].unwrap();
            groups.entry(li).or_insert_with(|| (lo, hi, Vec::new())).2.push((probe_no, probe_vec(i)));
        }
        let mut last_counted = vec![u32::MAX; scan_n];
        let mut count = vec![0u32; window.len()];
        let k32 = k.min(u32::MAX as usize) as u32;
        let mut cands: Vec<u32> = Vec::new();
        for (li, (lo, hi, probes)) in &groups {
            let (lo, hi) = (*lo, *hi);
            let l = &self.lists[*li as usize];
            info.scanned += (hi - lo) as u64;
            info.tests += ((hi - lo) * probes.len()) as u64;
            for e in lo..hi {
                let t = l.ids[e];
                let v = &l.vecs[e];
                for (j, pv) in probes {
                    if last_counted[*j] != t && l1_le(pv, v, k32) {
                        last_counted[*j] = t;
                        let c = &mut count[(t - wlo) as usize];
                        *c += 1;
                        if *c as usize == scan_thr {
                            cands.push(t);
                        }
                    }
                }
            }
        }
        if hybrid {
            let rest: Vec<(Option<(u32, usize, usize)>, [u16; 4])> = order[scan_n..]
                .iter()
                .map(|&(len, i)| (if len == 0 { None } else { ranges[&qv[i].0] }, probe_vec(i)))
                .collect();
            cands.retain(|&t| {
                let mut sat = count[(t - wlo) as usize] as usize;
                let mut remaining = rest.len();
                for (r, pv) in &rest {
                    if sat >= thr {
                        return true;
                    }
                    if sat + remaining < thr {
                        return false;
                    }
                    remaining -= 1;
                    let Some((li, lo, hi)) = r else { continue };
                    let l = &self.lists[*li as usize];
                    info.lookups += 1;
                    let mut e = lo + l.ids[*lo..*hi].partition_point(|&x| x < t);
                    while e < *hi && l.ids[e] == t {
                        if l1_le(pv, &l.vecs[e], k32) {
                            sat += 1;
                            break;
                        }
                        e += 1;
                    }
                }
                sat >= thr
            });
        }
        cands.sort_unstable();
        info.candidates = cands.len();
        out.extend_from_slice(&cands);
        debug_assert_eq!(out.len() - start_len, info.candidates);
        info
    }

    fn record(&self, info: &ProbeInfo) {
        let c = &self.counters;
        c.queries.fetch_add(1, Ordering::Relaxed);
        c.fallbacks.fetch_add(info.fallback as u64, Ordering::Relaxed);
        c.scanned.fetch_add(info.scanned, Ordering::Relaxed);
        c.tests.fetch_add(info.tests, Ordering::Relaxed);
        c.lookups.fetch_add(info.lookups, Ordering::Relaxed);
        c.candidates.fetch_add(info.candidates as u64, Ordering::Relaxed);
    }
}

impl CandidateSource for PostingsSource {
    fn name(&self) -> &str {
        match self.mode {
            ProbeMode::KPlus1 => "postings(k+1)",
            ProbeMode::TwoK => "postings(2k+2)",
            ProbeMode::All => "postings(all)",
        }
    }

    fn candidates(&self, query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        let info = self.probe(query.tree, query.k, window, out);
        self.record(&info);
    }
}

/// Cloneable handle so a caller can keep access to counters after handing the
/// source to the engine.
#[derive(Clone)]
pub struct SharedPostings(pub Arc<PostingsSource>);

impl SharedPostings {
    pub fn build(trees: &[ParsedTree], mode: ProbeMode) -> Self {
        Self(Arc::new(PostingsSource::build(trees, mode)))
    }
}

impl CandidateSource for SharedPostings {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn candidates(&self, query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        self.0.candidates(query, window, out)
    }
}
