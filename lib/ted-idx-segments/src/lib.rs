//! Partition-based ("pigeonhole") candidate index over preorder traversals
//! with structure-aware segment keys. See `docs/struct-segments.md` for the
//! proofs; the short version:
//!
//! * The preorder string of every data tree `T` (size `n`) is cut, for every
//!   level `i = 0..=L` with `2^i <= n`, into `m = 2^i` non-empty contiguous
//!   segments by a rule that depends on `(n, i, j)` only ([`seg_start`]).
//! * If `TED(Q, T) <= k` and `m >= k + 1`, an optimal edit mapping leaves at
//!   least `m - k` segments of `T` *untouched*: all their nodes are mapped,
//!   with equal labels, onto consecutive preorder positions of `Q`, and the
//!   sequence of `(label, clipped subtree size)` of the segment equals that of
//!   its image (clipped = replaced by a CLIP marker when the subtree reaches
//!   the last position of the fragment or beyond).
//! * If the segment starts at position `p` of `T` and its image at position
//!   `q` of `Q`, then with `d = q - p`, `D = |Q| - |T|`: `|d| + |D - d| <= k`,
//!   and the four-region vectors (left, ancestors, following, descendants) of
//!   the two first nodes differ by at most `k` in L1.
//! * At least one untouched segment `j` (0-based) additionally has
//!   `|d| <= j` and `|D - d| <= m - 1 - j` ("multi-match-aware" shifts).
//!
//! Key = `(n, level, j, hash64 of the (label, clipped size) sequence)`,
//! posting = `(tree id, depth and subtree size of the first node)`.
//! A query `(Q, k)` uses the level `ceil(log2(k + 1))`; trees smaller than
//! `2^level` cannot be filtered and are returned unconditionally (fallback).

mod preorder;

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rayon::prelude::*;
use rustc_hash::FxHashMap;
use ted_search::{CandidateSource, ParsedTree, QueryCtx};

pub use preorder::Pre;

/// Highest level the index accepts (`2^15` segments; counters are `u16`).
pub const MAX_LEVEL_LIMIT: u32 = 15;
/// Default maximum level: serves every `k <= 127` without total fallback.
pub const DEFAULT_MAX_LEVEL: u32 = 7;

/// First position of segment `j` (`0 <= j <= 2^level`, the value for
/// `j = 2^level` is `n`) of the level-`level` partition of a preorder string
/// of length `n`. All segments are non-empty iff `n >= 2^level`; boundaries of
/// level `i` are boundaries of level `i + 1`.
#[inline]
pub fn seg_start(n: usize, level: u32, j: usize) -> usize {
    ((j as u64 * n as u64) >> level) as usize
}

/// Smallest level whose partition has at least `k + 1` segments.
#[inline]
pub fn level_for_k(k: usize) -> u32 {
    (k as u64 + 1).next_power_of_two().trailing_zeros()
}

#[inline]
fn group_key(n: usize, level: u32, j: usize) -> u64 {
    ((n as u64) << 24) | ((level as u64) << 16) | j as u64
}

/// Posting payload: 12 bytes, fixed width.
#[derive(Debug, Clone, Copy)]
struct Payload {
    tree: u32,
    /// Number of ancestors of the first node of the segment.
    depth: u32,
    /// Subtree size (with the node) of the first node of the segment.
    sub: u32,
}

/// How the postings of one `(n, level, j)` group are matched against the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProbeMode {
    /// Per group: point lookups if the group has more postings than there are
    /// admissible shifts, else a scan of the group against the query's
    /// substring table.
    #[default]
    Auto,
    /// Always one point lookup per admissible shift.
    Probe,
    /// Always scan the group.
    Scan,
}

#[derive(Debug, Clone, Copy)]
pub struct SegmentConfig {
    /// Levels `0..=max_level` are indexed (`2^(max_level+1) - 1` postings per
    /// sufficiently large tree). Queries with `k >= 2^max_level` cannot use
    /// the index and get the whole window.
    pub max_level: u32,
    /// Also index the mirrored trees (preorder with children right-to-left =
    /// reversed postorder) and intersect the two candidate sets.
    pub mirror: bool,
    pub mode: ProbeMode,
    /// Test the four-region payload of the first node (Claim 3). Turning it
    /// off is only useful for measuring its effect.
    pub payload_test: bool,
    /// Require `2^level - k` distinct matching segments (counting form of the
    /// pigeonhole argument) instead of just one. Off is only for measurements.
    pub count_filter: bool,
    /// Use up to this many levels above the minimal one `ceil(log2(k+1))`
    /// (per data size `n`, as far as `2^level <= n` and `level <= max_level`):
    /// more and shorter segments, of which `2^level - k` must match.
    pub extra_levels: u32,
    /// Do not probe partitions whose segments would be shorter than this
    /// (`n / 2^level < min_seg_len`): extra levels are dropped first, and if
    /// the minimal level is still too fine the trees of that size are returned
    /// unfiltered. `1` = probe everything.
    pub min_seg_len: usize,
}

impl Default for SegmentConfig {
    fn default() -> Self {
        Self {
            max_level: DEFAULT_MAX_LEVEL,
            mirror: false,
            mode: ProbeMode::Auto,
            payload_test: true,
            count_filter: true,
            extra_levels: 0,
            min_seg_len: 1,
        }
    }
}

/// Counters accumulated over all queries answered by a [`SegmentSource`].
#[derive(Debug, Default)]
pub struct SegmentStats {
    pub queries: AtomicU64,
    /// Sum of window sizes.
    pub window: AtomicU64,
    /// Candidates returned.
    pub candidates: AtomicU64,
    /// Candidates returned unfiltered because the tree has fewer than
    /// `2^level` nodes.
    pub fallback_small: AtomicU64,
    /// Candidates returned unfiltered because their segments would be shorter
    /// than `min_seg_len`.
    pub fallback_short: AtomicU64,
    /// Candidates returned unfiltered because the query needs a level above
    /// `max_level`.
    pub fallback_level: AtomicU64,
    /// Queries that fell back completely for that reason.
    pub fallback_level_queries: AtomicU64,
    /// Point lookups (one per group and shift).
    pub probes: AtomicU64,
    /// Postings read by group scans.
    pub scanned: AtomicU64,
    /// Postings whose hash matched a query fragment at an admissible shift.
    pub hash_hits: AtomicU64,
    /// ... that also passed the payload test.
    pub payload_hits: AtomicU64,
}

/// Plain copy of [`SegmentStats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SegmentStatsSnapshot {
    pub queries: u64,
    pub window: u64,
    pub candidates: u64,
    pub fallback_small: u64,
    pub fallback_short: u64,
    pub fallback_level: u64,
    pub fallback_level_queries: u64,
    pub probes: u64,
    pub scanned: u64,
    pub hash_hits: u64,
    pub payload_hits: u64,
}

impl SegmentStats {
    pub fn snapshot(&self) -> SegmentStatsSnapshot {
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        SegmentStatsSnapshot {
            queries: g(&self.queries),
            window: g(&self.window),
            candidates: g(&self.candidates),
            fallback_small: g(&self.fallback_small),
            fallback_short: g(&self.fallback_short),
            fallback_level: g(&self.fallback_level),
            fallback_level_queries: g(&self.fallback_level_queries),
            probes: g(&self.probes),
            scanned: g(&self.scanned),
            hash_hits: g(&self.hash_hits),
            payload_hits: g(&self.payload_hits),
        }
    }

    pub fn reset(&self) {
        for a in [
            &self.queries,
            &self.window,
            &self.candidates,
            &self.fallback_small,
            &self.fallback_short,
            &self.fallback_level,
            &self.fallback_level_queries,
            &self.probes,
            &self.scanned,
            &self.hash_hits,
            &self.payload_hits,
        ] {
            a.store(0, Ordering::Relaxed);
        }
    }
}

/// One sorted run of postings: the in-memory image of the B+-tree leaf level
/// over `(n, level, j, hash)`.
struct SegmentIndex {
    mirrored: bool,
    /// `(n, level, j)` -> range in `hashes` / `payload`.
    dir: FxHashMap<u64, (u32, u32)>,
    /// Sorted by `(n, level, j, hash, tree)`.
    hashes: Vec<u64>,
    payload: Vec<Payload>,
}

#[derive(Clone, Copy)]
struct Entry {
    group: u64,
    hash: u64,
    payload: Payload,
}

impl SegmentIndex {
    fn build(trees: &[ParsedTree], max_level: u32, mirrored: bool, pw: &[u64]) -> Self {
        let mut entries: Vec<Entry> = trees
            .par_iter()
            .enumerate()
            .flat_map_iter(|(id, t)| {
                let pre = Pre::new(t, mirrored);
                let n = pre.len();
                let mut v = Vec::new();
                let mut level = 0u32;
                while level <= max_level && (1usize << level) <= n {
                    for j in 0..1usize << level {
                        let (p, e) = (seg_start(n, level, j), seg_start(n, level, j + 1));
                        v.push(Entry {
                            group: group_key(n, level, j),
                            hash: pre.frag_hash(pw, p, e),
                            payload: Payload { tree: id as u32, depth: pre.depth[p], sub: pre.size[p] },
                        });
                    }
                    level += 1;
                }
                v
            })
            .collect();
        assert!(entries.len() < u32::MAX as usize, "too many postings for u32 offsets");
        entries.par_sort_unstable_by_key(|e| (e.group, e.hash, e.payload.tree));
        let mut dir: FxHashMap<u64, (u32, u32)> = FxHashMap::default();
        let mut start = 0usize;
        for i in 1..=entries.len() {
            if i == entries.len() || entries[i].group != entries[start].group {
                dir.insert(entries[start].group, (start as u32, i as u32));
                start = i;
            }
        }
        Self {
            mirrored,
            dir,
            hashes: entries.iter().map(|e| e.hash).collect(),
            payload: entries.iter().map(|e| e.payload).collect(),
        }
    }

    fn entries(&self) -> usize {
        self.hashes.len()
    }

    fn bytes(&self) -> usize {
        self.hashes.len() * (8 + std::mem::size_of::<Payload>()) + self.dir.len() * 24
    }
}

/// Size and build statistics of a [`SegmentSource`].
#[derive(Debug, Clone, Copy)]
pub struct SegmentIndexInfo {
    pub trees: usize,
    pub max_level: u32,
    pub mirror: bool,
    /// Postings over all levels (both traversals if `mirror`).
    pub entries: usize,
    /// `(n, level, j)` groups.
    pub groups: usize,
    /// In-memory bytes of postings and directory.
    pub bytes: usize,
    pub build_ms: f64,
}

/// [`CandidateSource`] backed by the segment index.
pub struct SegmentSource {
    cfg: SegmentConfig,
    /// Size of every tree (ids are positions in the size-sorted collection).
    sizes: Vec<u32>,
    pw: Vec<u64>,
    indexes: Vec<SegmentIndex>,
    stats: Arc<SegmentStats>,
    name: String,
    build_ms: f64,
}

/// Per-query scratch of one index pass over the filterable part of the window.
struct Marks {
    /// Number of distinct segments with a match, per tree.
    cnt: Vec<u16>,
    /// `j + 1` of the last segment counted, per tree.
    last: Vec<u16>,
    /// A match at a multi-match-aware shift was seen, per tree.
    good: Vec<bool>,
}

impl SegmentSource {
    /// Build the index over a size-sorted collection (the engine's order).
    pub fn build(trees: &[ParsedTree], cfg: SegmentConfig) -> Self {
        assert!(cfg.max_level <= MAX_LEVEL_LIMIT, "max_level must be <= {MAX_LEVEL_LIMIT}");
        let t = std::time::Instant::now();
        let sizes: Vec<u32> = trees.iter().map(|t| t.count() as u32).collect();
        assert!(sizes.windows(2).all(|w| w[0] <= w[1]), "collection must be sorted by size");
        let max_n = sizes.last().copied().unwrap_or(0) as usize;
        let pw = preorder::powers(max_n);
        let mut indexes = vec![SegmentIndex::build(trees, cfg.max_level, false, &pw)];
        if cfg.mirror {
            indexes.push(SegmentIndex::build(trees, cfg.max_level, true, &pw));
        }
        let mut name = format!("segments(L={}", cfg.max_level);
        if cfg.mirror {
            name.push_str(",mirror");
        }
        if cfg.extra_levels > 0 {
            name.push_str(&format!(",extra={}", cfg.extra_levels));
        }
        if cfg.min_seg_len > 1 {
            name.push_str(&format!(",minlen={}", cfg.min_seg_len));
        }
        name.push(')');
        Self {
            cfg,
            sizes,
            pw,
            indexes,
            stats: Arc::new(SegmentStats::default()),
            name,
            build_ms: t.elapsed().as_secs_f64() * 1e3,
        }
    }

    /// Shared handle to the query counters (keep a clone before moving the
    /// source into the engine).
    pub fn stats(&self) -> Arc<SegmentStats> {
        Arc::clone(&self.stats)
    }

    pub fn info(&self) -> SegmentIndexInfo {
        SegmentIndexInfo {
            trees: self.sizes.len(),
            max_level: self.cfg.max_level,
            mirror: self.cfg.mirror,
            entries: self.indexes.iter().map(|i| i.entries()).sum(),
            groups: self.indexes.iter().map(|i| i.dir.len()).sum(),
            bytes: self.indexes.iter().map(|i| i.bytes()).sum::<usize>() + self.sizes.len() * 4,
            build_ms: self.build_ms,
        }
    }

    /// One pass of one index over the trees `lo..hi` (all of size
    /// `>= 2^base_level`): clears `ok[tree - lo]` for every tree that fails the
    /// test of this index.
    fn pass(&self, idx: &SegmentIndex, pre: &Pre, k: usize, base_level: u32, lo: usize, hi: usize, ok: &mut [bool]) {
        let mut marks = Marks { cnt: vec![0; hi - lo], last: vec![0; hi - lo], good: vec![false; hi - lo] };
        let nq = pre.len() as i64;
        let ki = k as i64;
        // substring tables of the query, one per fragment length, built lazily:
        // (len, sorted (hash, start))
        let mut qtables: Vec<(usize, Vec<(u64, u32)>)> = Vec::new();
        let (mut probes, mut scanned, mut hash_hits, mut payload_hits) = (0u64, 0u64, 0u64, 0u64);

        let mut id = lo;
        while id < hi {
            let n = self.sizes[id] as usize;
            let grp = id..id + self.sizes[id..hi].partition_point(|&s| s as usize == n);
            id = grp.end;
            // level for this size: minimal, plus extra levels while they fit
            let mut level = base_level;
            while level < base_level + self.cfg.extra_levels
                && level < self.cfg.max_level
                && (2usize << level) <= n
                && (n >> (level + 1)) >= self.cfg.min_seg_len
            {
                level += 1;
            }
            if (n >> level) < self.cfg.min_seg_len {
                // segments too short to be worth probing: keep the trees
                if !idx.mirrored {
                    self.stats.fallback_short.fetch_add(grp.len() as u64, Ordering::Relaxed);
                }
                continue;
            }
            let m = 1usize << level;
            let tau = if self.cfg.count_filter { m - k } else { 1 };
            let ni = n as i64;
            let big_d = nq - ni; // D = |Q| - |T|
            let slack = ki - big_d.abs();
            if slack < 0 {
                // outside the size window: cannot be a result
                ok[grp.start - lo..grp.end - lo].fill(false);
                continue;
            }
            // all d with |d| + |D - d| <= k
            let d_lo = big_d.min(0) - slack / 2;
            let d_hi = big_d.max(0) + slack / 2;
            for j in 0..m {
                let Some(&(gs, ge)) = idx.dir.get(&group_key(n, level, j)) else { continue };
                let (gs, ge) = (gs as usize, ge as usize);
                let p = seg_start(n, level, j) as i64;
                let len = seg_start(n, level, j + 1) as i64 - p;
                let ji = j as i64;
                let right = (m - 1 - j) as i64;
                // shifts at which a match of this segment may be counted
                let (mut s_lo, mut s_hi) = (d_lo, d_hi);
                if tau == 1 {
                    // only the multi-match-aware shifts are needed
                    s_lo = s_lo.max(-ji).max(big_d - right);
                    s_hi = s_hi.min(ji).min(big_d + right);
                }
                // the fragment must lie inside the query
                s_lo = s_lo.max(-p);
                s_hi = s_hi.min(nq - len - p);
                if s_lo > s_hi {
                    continue;
                }
                let mut on_hit = |i: usize, d: i64| {
                    hash_hits += 1;
                    let pl = idx.payload[i];
                    let q = (p + d) as usize;
                    if self.cfg.payload_test {
                        // four regions of the first node: T at position p, Q at q
                        let (dt, st) = (pl.depth as i64, pl.sub as i64);
                        let (dq, sq) = (pre.depth[q] as i64, pre.size[q] as i64);
                        let l1 = (dt - dq).abs()
                            + ((p - dt) - (q as i64 - dq)).abs()
                            + (st - sq).abs()
                            + ((ni - p - st) - (nq - q as i64 - sq)).abs();
                        if l1 > ki {
                            return;
                        }
                    }
                    payload_hits += 1;
                    let t = pl.tree as usize;
                    if t < lo || t >= hi {
                        return; // not in the window (cannot happen for a sorted collection)
                    }
                    let t = t - lo;
                    if marks.last[t] != j as u16 + 1 {
                        marks.last[t] = j as u16 + 1;
                        marks.cnt[t] += 1;
                    }
                    if d.abs() <= ji && (big_d - d).abs() <= right {
                        marks.good[t] = true;
                    }
                };
                let shifts = (s_hi - s_lo + 1) as usize;
                let scan = match self.cfg.mode {
                    ProbeMode::Probe => false,
                    ProbeMode::Scan => true,
                    ProbeMode::Auto => ge - gs < shifts,
                };
                let len = len as usize;
                if !scan {
                    let group = &idx.hashes[gs..ge];
                    for d in s_lo..=s_hi {
                        let q = (p + d) as usize;
                        let h = pre.frag_hash(&self.pw, q, q + len);
                        probes += 1;
                        let mut i = gs + group.partition_point(|&x| x < h);
                        while i < ge && idx.hashes[i] == h {
                            on_hit(i, d);
                            i += 1;
                        }
                    }
                } else {
                    let ti = match qtables.iter().position(|(l, _)| *l == len) {
                        Some(ti) => ti,
                        None => {
                            let mut tab: Vec<(u64, u32)> = (0..=pre.len() - len)
                                .map(|q| (pre.frag_hash(&self.pw, q, q + len), q as u32))
                                .collect();
                            tab.sort_unstable();
                            qtables.push((len, tab));
                            qtables.len() - 1
                        }
                    };
                    let tab = &qtables[ti].1;
                    scanned += (ge - gs) as u64;
                    for i in gs..ge {
                        let h = idx.hashes[i];
                        let mut x = tab.partition_point(|&(th, _)| th < h);
                        while x < tab.len() && tab[x].0 == h {
                            let d = tab[x].1 as i64 - p;
                            if d >= s_lo && d <= s_hi {
                                on_hit(i, d);
                            }
                            x += 1;
                        }
                    }
                }
            }
            for t in grp.start - lo..grp.end - lo {
                ok[t] &= marks.cnt[t] as usize >= tau && marks.good[t];
            }
        }
        let s = &self.stats;
        s.probes.fetch_add(probes, Ordering::Relaxed);
        s.scanned.fetch_add(scanned, Ordering::Relaxed);
        s.hash_hits.fetch_add(hash_hits, Ordering::Relaxed);
        s.payload_hits.fetch_add(payload_hits, Ordering::Relaxed);
    }
}

impl CandidateSource for SegmentSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn candidates(&self, query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        let s = &self.stats;
        s.queries.fetch_add(1, Ordering::Relaxed);
        s.window.fetch_add(window.len() as u64, Ordering::Relaxed);
        let before = out.len();
        let k = query.k;
        let level = level_for_k(k);
        if level > self.cfg.max_level || window.is_empty() {
            // not enough segments indexed for this k: nothing can be pruned
            out.extend(window.start as u32..window.end as u32);
            if !window.is_empty() {
                s.fallback_level.fetch_add(window.len() as u64, Ordering::Relaxed);
                s.fallback_level_queries.fetch_add(1, Ordering::Relaxed);
            }
            s.candidates.fetch_add((out.len() - before) as u64, Ordering::Relaxed);
            return;
        }
        let m = 1usize << level;
        // trees with fewer than m nodes have no level-`level` partition
        let lo = window.start + self.sizes[window.clone()].partition_point(|&sz| (sz as usize) < m);
        let hi = window.end;
        out.extend(window.start as u32..lo as u32);
        s.fallback_small.fetch_add((lo - window.start) as u64, Ordering::Relaxed);
        if lo < hi {
            let mut keep: Vec<bool> = vec![true; hi - lo];
            for idx in &self.indexes {
                let pre = Pre::new(query.tree, idx.mirrored);
                self.pass(idx, &pre, k, level, lo, hi, &mut keep);
            }
            out.extend(keep.iter().enumerate().filter(|(_, &kp)| kp).map(|(t, _)| (lo + t) as u32));
        }
        s.candidates.fetch_add((out.len() - before) as u64, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ted_search::{parse_single, LabelDict};

    #[test]
    fn segment_rule() {
        for n in 1usize..200 {
            for level in 0..=8u32 {
                let m = 1usize << level;
                assert_eq!(seg_start(n, level, 0), 0);
                assert_eq!(seg_start(n, level, m), n);
                let nonempty = (0..m).all(|j| seg_start(n, level, j) < seg_start(n, level, j + 1));
                assert_eq!(nonempty, n >= m, "n={n} level={level}");
                for j in 0..=m {
                    // boundaries nest
                    assert_eq!(seg_start(n, level, j), seg_start(n, level + 1, 2 * j));
                }
            }
        }
        assert_eq!(level_for_k(0), 0);
        assert_eq!(level_for_k(1), 1);
        assert_eq!(level_for_k(2), 2);
        assert_eq!(level_for_k(3), 2);
        assert_eq!(level_for_k(4), 3);
        assert_eq!(level_for_k(63), 6);
        assert_eq!(level_for_k(64), 7);
    }

    #[test]
    fn fast_hash_equals_definition() {
        let mut ld = LabelDict::new();
        let mut x = 12345u64;
        let mut rnd = move || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) as usize
        };
        for case in 0..300 {
            let n = 1 + rnd() % 40;
            let mut parent = vec![0usize; n];
            for (i, p) in parent.iter_mut().enumerate().skip(1) {
                *p = match case % 3 {
                    0 => rnd() % i,
                    1 => i - 1 - (rnd() % 2).min(i - 1),
                    _ => (rnd() % 3).min(i - 1),
                };
            }
            let mut ch = vec![vec![]; n];
            for i in 1..n {
                ch[parent[i]].push(i);
            }
            fn emit(i: usize, ch: &[Vec<usize>], rnd: &mut dyn FnMut() -> usize, out: &mut String) {
                out.push('{');
                out.push((b'a' + (rnd() % 2) as u8) as char);
                for &c in &ch[i] {
                    emit(c, ch, rnd, out);
                }
                out.push('}');
            }
            let mut s = String::new();
            emit(0, &ch, &mut rnd, &mut s);
            let t = parse_single(s, &mut ld);
            for mirrored in [false, true] {
                let pre = Pre::new(&t, mirrored);
                assert_eq!(pre.len(), n);
                assert_eq!(pre.size[0] as usize, n);
                let pw = preorder::powers(n);
                for q in 0..n {
                    // subtree interval and parent are consistent
                    let end = q + pre.size[q] as usize;
                    for i in q + 1..end {
                        assert!(pre.parent[i] as usize >= q);
                    }
                    if end < n {
                        assert!((pre.parent[end] as usize) < q);
                    }
                    for e in q + 1..=n {
                        assert_eq!(pre.frag_hash(&pw, q, e), pre.frag_hash_direct(q, e));
                    }
                }
            }
        }
    }
}
