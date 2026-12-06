//! TopDiff with string-edit-distance error budgets ("topdiff-sed") and a
//! reusable workspace.
//!
//! Same contract as [`crate::ted_k`]: the exact unit-cost tree edit distance if
//! it is `<= k`, otherwise exactly `k + 1`. Differences to the foundation
//! implementation in `lib.rs`:
//!
//! * **Workspace** ([`Workspace`]): all matrices and scratch vectors are
//!   reused across calls (the foundation allocates two `f64` band matrices per
//!   call). Cells are `u16`.
//! * **Budgets** ([`BudgetConfig`]): the budget of a subtree pair `(x, y)` is
//!   `k - LB_out(x, y)` where `LB_out` is a lower bound on the cost every edit
//!   mapping containing `x -> y` has OUTSIDE the two subtrees. The foundation
//!   uses node-count differences only; here the maximum of that bound and of
//!   prefix + suffix string edit distances of the preorder / postorder label
//!   strings is used (see `docs/topdiff-sed-budget.md` for the derivation).
//! * **Cell budgets**: with the postorder tables, every single cell of a
//!   forest-distance DP gets its own cut-off, and a row is restricted to the
//!   columns through which a postorder alignment of cost `<= k` can pass
//!   (the "k-corridor"). Rows are written lazily, so an empty row costs O(1).
//! * **Order of the keyroot subproblems**: ascending `(keyroot_1, keyroot_2)`
//!   (the classic Zhang-Shasha order), which is a topological order of the
//!   subtree-distance dependencies for ANY relevance predicate.
//! * **Counters** ([`Counters`]) are deterministic and always on.
//!
//! Safety net independent of the budgets: every value written to the subtree
//! distance matrix is the cost of a real edit script, so the returned distance
//! can never be too SMALL. A budget that was wrongly too tight could only turn
//! a true result into `k + 1`; that is what the differential tests check.

use crate::{ted_k, TopDiffIndex};
use std::time::Instant;
use tree_parsing::LabelId;

/// "Infinite" cell value. `2 * INF + 1` still fits in `u16`.
const INF: u16 = 20_000;
/// Largest `k` handled with `u16` cells; above it the foundation is used.
const MAX_K: i32 = 16_000;

/// Apply the cell budget `k - F(left) - G(after)` to every computed cell (on
/// top of clamping the rows to the corridor). Kept as a switch for ablation.
const PER_CELL_CUT: bool = true;
/// See [`BudgetConfig::adaptive`].
const ADAPTIVE_RATIO: u64 = 2;

/// Which lower bounds on the outside cost are used for the budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetConfig {
    /// Prefix/suffix string distance of the PREORDER label strings.
    pub preorder: bool,
    /// Prefix/suffix string distance of the POSTORDER label strings.
    pub postorder: bool,
    /// Restrict string alignments to node pairs that are structurally
    /// possible within the remaining budget (the sed-struct idea).
    pub structural: bool,
    /// Per-cell budgets inside the forest-distance DP from the postorder
    /// tables (needs `postorder`): a forest cell is computed only if a
    /// postorder alignment of cost `<= k` can pass through it.
    pub cell_budget: bool,
    /// Decide per pair whether the string tables are worth building: a first
    /// scan with node-count budgets bounds the forest-DP work; the tables are
    /// built only if that bound is at least `ADAPTIVE_RATIO` times their size.
    pub adaptive: bool,
}

impl BudgetConfig {
    /// Node-count budgets only (what the foundation does).
    pub const TRIVIAL: Self = Self {
        preorder: false,
        postorder: false,
        structural: false,
        cell_budget: false,
        adaptive: false,
    };
    /// The default of `--verifier topdiff-sed`: plain postorder string
    /// tables, pair budgets and per-cell budgets, tables always built. This
    /// was the fastest configuration on every benchmark dataset; the other
    /// switches reduce the DP work a little further but cost more than they
    /// save (see `docs/topdiff-sed-budget.md`).
    pub const SED: Self = Self {
        preorder: false,
        postorder: true,
        structural: false,
        cell_budget: true,
        adaptive: false,
    };
    /// Every bound switched on, tables always built (for tests/experiments).
    pub const SED_ALL: Self = Self {
        preorder: true,
        postorder: true,
        structural: true,
        cell_budget: true,
        adaptive: false,
    };

    #[inline]
    fn uses_sed(self) -> bool {
        self.preorder || self.postorder
    }
}

/// Deterministic work counters, accumulated over all calls on a workspace.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    /// Calls that reached the algorithm (sizes within `k`).
    pub calls: u64,
    /// Calls answered `k + 1` by the forward string DP alone.
    pub sed_rejects: u64,
    /// Calls for which the adaptive rule did not build the string tables.
    pub sed_skipped: u64,
    /// Node pairs of the k-strip that were examined for relevance.
    pub strip_pairs: u64,
    /// Node pairs found relevant (budget >= size difference).
    pub relevant_pairs: u64,
    /// Keyroot-pair subproblems (forest-distance DPs run).
    pub subproblems: u64,
    /// Forest-distance DP cells computed.
    pub fd_cells: u64,
    /// String DP cells computed for the budget tables.
    pub sed_cells: u64,
    /// Wall time inside the string tables (only if `Workspace::time_sed`).
    pub sed_ns: u64,
    /// Wall time of the relevance scan (only if `Workspace::time_sed`).
    pub scan_ns: u64,
    /// Wall time of the forest-distance DPs (only if `Workspace::time_sed`).
    pub dp_ns: u64,
}

impl Counters {
    pub fn add(&mut self, o: &Counters) {
        self.calls += o.calls;
        self.sed_rejects += o.sed_rejects;
        self.sed_skipped += o.sed_skipped;
        self.strip_pairs += o.strip_pairs;
        self.relevant_pairs += o.relevant_pairs;
        self.subproblems += o.subproblems;
        self.fd_cells += o.fd_cells;
        self.sed_cells += o.sed_cells;
        self.sed_ns += o.sed_ns;
        self.scan_ns += o.scan_ns;
        self.dp_ns += o.dp_ns;
    }
}

/// One symbol of a traversal string with the node counts used by the
/// structural restriction. `cov*` are the two node classes that lie in the
/// part of the string the DP has already consumed when it reaches the node,
/// `rem*` the two classes that are still ahead.
#[derive(Debug, Clone, Copy, Default)]
struct SedNode {
    label: LabelId,
    cov0: i32,
    cov1: i32,
    rem0: i32,
    rem1: i32,
}

#[derive(Debug, Clone, Copy)]
struct KrEntry {
    ky: i32,
    x_l: i32,
    y_l: i32,
    e: i32,
}

/// Reusable scratch space for [`ted_k_budget`]. Not thread safe; use one per
/// thread. Grows to the largest pair seen and never shrinks.
#[derive(Default)]
pub struct Workspace {
    td: Vec<u16>,
    fd: Vec<u16>,
    /// 0: postorder forward, 1: postorder backward, 2: preorder forward, 3: preorder backward
    tabs: [Vec<u16>; 4],
    nodes1: [Vec<SedNode>; 4],
    nodes2: [Vec<SedNode>; 4],
    /// k-corridor of the postorder strings: for every prefix length `gi` of
    /// tree 1 the range of prefix lengths `gj` of tree 2 with
    /// `F(gi, gj) + G(gi, gj) <= k` (empty if `lo > hi`).
    cor_lo: Vec<i32>,
    cor_hi: Vec<i32>,
    /// Relevant pairs of the node-count scan (adaptive mode), in scan order.
    rel: Vec<(u32, u32)>,
    /// Written column range per forest-DP row (see `tree_dist`).
    rng: Vec<(u32, u32)>,
    stamp: Vec<u32>,
    slot: Vec<u32>,
    epoch: u32,
    krs: Vec<KrEntry>,
    /// Accumulated over all calls; reset with `counters = Counters::default()`.
    pub counters: Counters,
    /// Measure the wall time of the three phases into `counters.sed_ns`,
    /// `scan_ns` and `dp_ns` (three clock reads per call; off by default).
    pub time_sed: bool,
    /// Overrides `ADAPTIVE_RATIO` of the adaptive mode (experiments, tests):
    /// `Some(0)` always builds the tables, a huge value never does.
    pub adaptive_ratio: Option<u64>,
}

impl Workspace {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Fills the four traversal strings of one tree.
fn build_nodes(t: &TopDiffIndex, out: &mut [Vec<SedNode>; 4], cfg: BudgetConfig) {
    let n = t.tree_size as usize;
    for v in out.iter_mut() {
        v.clear();
    }
    if cfg.postorder {
        out[0].resize(n, SedNode::default());
        out[1].resize(n, SedNode::default());
    }
    if cfg.preorder {
        out[2].resize(n, SedNode::default());
        out[3].resize(n, SedNode::default());
    }
    let ni = n as i32;
    for x in 0..n {
        let label = t.postl_to_label_id[x];
        let s = t.postl_to_size[x];
        let a = t.postl_to_depth[x]; // ancestors
        let l = x as i32 + 1 - s; // nodes to the left (before x in pre- and postorder, not ancestors)
        let d = s - 1; // descendants
        let r = ni - x as i32 - 1 - a; // nodes to the right (after x in pre- and postorder, not descendants)
        if cfg.postorder {
            // Postorder: before x = left + descendants, after x = ancestors + right.
            out[0][x] = SedNode { label, cov0: l, cov1: d, rem0: a, rem1: r };
            out[1][n - 1 - x] = SedNode { label, cov0: a, cov1: r, rem0: l, rem1: d };
        }
        if cfg.preorder {
            // Preorder: before x = left + ancestors, after x = descendants + right.
            let p = (a + l) as usize;
            out[2][p] = SedNode { label, cov0: l, cov1: a, rem0: d, rem1: r };
            out[3][n - 1 - p] = SedNode { label, cov0: d, cov1: r, rem0: l, rem1: a };
        }
    }
}

/// The diagonals `d = j - i` (prefix lengths `i` of tree/string 1, `j` of 2)
/// through which an alignment of cost `<= k` can pass: the prefixes cost at
/// least `|d|` and the suffixes at least `|d - (n2 - n1)|`. Returns
/// `(up, dn)` with `-dn <= d <= up`; both are `<= k`. Requires `|n2 - n1| <= k`.
#[inline]
fn ukkonen_band(n1: i32, n2: i32, k: i32) -> (i32, i32) {
    let delta = n2 - n1;
    let h = (k - delta.abs()) / 2;
    (delta.max(0) + h, h - delta.min(0))
}

/// Banded string edit distance table between `a` and `b`.
///
/// `tab` gets `(|a| + 1)` rows of `2k + 3` cells; cell `(i, j)` (prefix
/// lengths, `|i - j| <= k`) is at `i * (2k + 3) + (j + k + 1 - i)` and holds
/// `min(D(i, j), k + 1)`, or `k + 1` if the cell is outside [`ukkonen_band`]
/// (no alignment of cost `<= k` passes there). Cells of a row outside
/// `0 <= j <= |b|` and the two sentinel cells hold `k + 1`.
///
/// With `structural`, the diagonal step that aligns `a[i-1]` with `b[j-1]`
/// (match or substitution) is allowed only if
/// `max(D(i-1, j-1), |Δcov0| + |Δcov1|) + cost + |Δrem0| + |Δrem1| <= k`.
///
/// Returns `D(|a|, |b|)` capped at `k + 1` and the number of cells computed.
/// Requires `||a| - |b|| <= k`.
#[inline(always)]
fn sed_table_impl(tab: &mut Vec<u16>, a: &[SedNode], b: &[SedNode], k: usize, structural: bool) -> (u16, u64) {
    let (n1, n2) = (a.len(), b.len());
    let w = 2 * k + 3;
    let cap = (k + 1) as u16;
    let ki = k as i32;
    let need = (n1 + 1) * w;
    if tab.len() < need {
        tab.resize(need, 0);
    }
    let mut cells = 0u64;
    // Only the diagonals d = j - i with |d| + |d - (n2 - n1)| <= k can carry an
    // alignment of cost <= k (Ukkonen); everything else stays at `cap`.
    let (up, dn) = ukkonen_band(n1 as i32, n2 as i32, k as i32);
    let (up, dn) = (up as usize, dn as usize);
    {
        let row0 = &mut tab[..w];
        row0.fill(cap);
        for j in 0..=n2.min(up) {
            row0[j + k + 1] = j as u16;
        }
    }
    for i in 1..=n1 {
        let (head, tail) = tab.split_at_mut(i * w);
        let prev = &head[(i - 1) * w..];
        let row = &mut tail[..w];
        row.fill(cap);
        if i <= dn {
            row[k + 1 - i] = i as u16;
        }
        let jlo = if i > dn { i - dn } else { 1 };
        let jhi = n2.min(i + up);
        if jlo > jhi {
            continue;
        }
        cells += (jhi - jlo + 1) as u64;
        let an = a[i - 1];
        // Cell (i, j) is at d = j + k + 1 - i; `up` = prev[d + 1], `diag` = prev[d].
        let m = jhi - jlo + 1;
        let d0 = jlo + k + 1 - i;
        let (row_l, row_r) = row.split_at_mut(d0);
        let mut left = row_l[d0 - 1];
        let prev_w = prev[d0..d0 + m + 1].windows(2);
        for ((cell, bn), pw) in row_r[..m].iter_mut().zip(&b[jlo - 1..jhi]).zip(prev_w) {
            let cost = (an.label != bn.label) as u16;
            let cand = pw[0] + cost;
            let ok = !structural || {
                let cov = (an.cov0 - bn.cov0).abs() + (an.cov1 - bn.cov1).abs();
                let rem = (an.rem0 - bn.rem0).abs() + (an.rem1 - bn.rem1).abs();
                // `cand` = prefix cost + cost of this pair
                (cand as i32).max(cov + cost as i32) + rem <= ki
            };
            // Everything that does not depend on the left neighbour first, so
            // the loop-carried chain is one add and one min.
            let t = (pw[1] + 1).min(if ok { cand } else { cap }).min(cap);
            let v = (left + 1).min(t);
            *cell = v;
            left = v;
        }
    }
    (tab[n1 * w + (n2 + k + 1 - n1)], cells)
}

fn sed_table(tab: &mut Vec<u16>, a: &[SedNode], b: &[SedNode], k: usize, structural: bool) -> (u16, u64) {
    // Two monomorphic copies so the flag is not tested per cell.
    if structural {
        sed_table_impl(tab, a, b, k, true)
    } else {
        sed_table_impl(tab, a, b, k, false)
    }
}

/// Bounded TED with the default `topdiff-sed` configuration ([`BudgetConfig::SED`]).
pub fn ted_k_sed(ws: &mut Workspace, t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32) -> i32 {
    ted_k_budget(ws, t1, t2, k, BudgetConfig::SED)
}

/// Bounded TED with node-count budgets only, but with the workspace, `u16`
/// cells and the topological subproblem order of this module.
pub fn ted_k_ws(ws: &mut Workspace, t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32) -> i32 {
    ted_k_budget(ws, t1, t2, k, BudgetConfig::TRIVIAL)
}

/// Bounded tree edit distance: exact value if `<= k`, else exactly `k + 1`.
/// See the module docs.
pub fn ted_k_budget(
    ws: &mut Workspace,
    t1: &TopDiffIndex,
    t2: &TopDiffIndex,
    k: i32,
    cfg: BudgetConfig,
) -> i32 {
    debug_assert!(k >= 0, "ted_k requires k >= 0");
    if t1.tree_size == 0 || t2.tree_size == 0 {
        let d = t1.tree_size.max(t2.tree_size);
        return if d <= k { d } else { k + 1 };
    }
    let k_eff = k.min(t1.tree_size + t2.tree_size);
    if k_eff > MAX_K {
        return ted_k(t1, t2, k);
    }
    if (t1.tree_size - t2.tree_size).abs() > k_eff {
        return k + 1;
    }
    let d = run(ws, t1, t2, k_eff, cfg);
    if d <= k_eff {
        d
    } else {
        k + 1
    }
}

fn run(ws: &mut Workspace, t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32, cfg: BudgetConfig) -> i32 {
    let n1 = t1.tree_size;
    let n2 = t2.tree_size;
    let ku = k as usize;
    ws.counters.calls += 1;

    // ---- relevant pairs -> keyroot subproblems (and string tables) -------
    let t_scan = ws.time_sed.then(Instant::now);
    let sed_ns_before = ws.counters.sed_ns;
    let mut use_sed = cfg.uses_sed();
    let mut scanned = None;
    if use_sed && cfg.adaptive {
        // Node-count scan first: it gives an upper bound on the forest-DP
        // cells without string tables. The tables only pay off if that work
        // is large compared with the tables themselves.
        scanned = Some(scan(ws, t1, t2, k, false, false, false, true));
        let est: u64 = ws
            .krs
            .iter()
            .map(|ent| {
                let xs = t1.postl_to_size[ent.x_l as usize] as u64;
                let ys = t2.postl_to_size[ent.y_l as usize] as u64;
                xs * ys.min(2 * ent.e as u64 + 1)
            })
            .sum();
        let n_tabs = 2 * (cfg.postorder as u64 + cfg.preorder as u64);
        let sed_cost = n_tabs * (n1 as u64 + 1) * (2 * ku as u64 + 1).min(n2 as u64 + 1);
        if est < ws.adaptive_ratio.unwrap_or(ADAPTIVE_RATIO).saturating_mul(sed_cost) {
            use_sed = false;
            ws.counters.sed_skipped += 1;
        }
    }
    if use_sed {
        if !build_tables(ws, t1, t2, k, cfg) {
            return k + 1;
        }
        scanned = Some(match scanned {
            // The node-count scan recorded its relevant pairs: only those can
            // be relevant under the (pointwise smaller) string budgets.
            Some((strip, _)) => (strip, rescan(ws, t1, t2, k, cfg.postorder, cfg.preorder)),
            None => scan(ws, t1, t2, k, cfg.postorder, cfg.preorder, cfg.cell_budget && cfg.postorder, false),
        });
    } else if scanned.is_none() {
        scanned = Some(scan(ws, t1, t2, k, false, false, false, false));
    }
    let (strip_pairs, relevant_pairs) = scanned.unwrap();
    ws.counters.strip_pairs += strip_pairs;
    ws.counters.relevant_pairs += relevant_pairs;
    ws.counters.subproblems += ws.krs.len() as u64;
    let use_cells = use_sed && cfg.cell_budget && cfg.postorder;

    // ---- forest distances, ascending (keyroot_1, keyroot_2) -------------
    let t_dp = ws.time_sed.then(Instant::now);
    if let (Some(a), Some(b)) = (t_scan, t_dp) {
        // everything before the DP that is not string-table time
        let sed = ws.counters.sed_ns - sed_ns_before;
        ws.counters.scan_ns += ((b - a).as_nanos() as u64).saturating_sub(sed);
    }
    let w_td = 2 * ku + 1;
    let td_len = n1 as usize * w_td;
    if ws.td.len() < td_len {
        ws.td.resize(td_len, INF);
    }
    ws.td[..td_len].fill(INF);
    let fd_len = (n1 as usize + 1) * (2 * ku + 3);
    if ws.fd.len() < fd_len {
        ws.fd.resize(fd_len, INF);
    }
    let mut fd_cells = 0u64;
    let cell_tabs = use_cells.then(|| CellTabs {
        f: &ws.tabs[0],
        g: &ws.tabs[1],
        cor_lo: &ws.cor_lo,
        cor_hi: &ws.cor_hi,
    });
    for ent in &ws.krs {
        fd_cells += tree_dist(&mut ws.td, &mut ws.fd, &mut ws.rng, t1, t2, ent.x_l, ent.y_l, k, ent.e, cell_tabs);
    }
    ws.counters.fd_cells += fd_cells;
    if let Some(t) = t_dp {
        ws.counters.dp_ns += t.elapsed().as_nanos() as u64;
    }

    let res = ws.td[(n1 as usize - 1) * w_td + (n2 - n1 + k) as usize];
    if res as i32 > k {
        k + 1
    } else {
        res as i32
    }
}

/// Builds the string tables (and the corridor) of the configuration. Returns
/// `false` if a forward table already proves TED > k.
fn build_tables(ws: &mut Workspace, t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32, cfg: BudgetConfig) -> bool {
    let (n1, n2) = (t1.tree_size, t2.tree_size);
    let ku = k as usize;
    let w_sed = 2 * ku + 3;
    {
        let t0 = ws.time_sed.then(Instant::now);
        build_nodes(t1, &mut ws.nodes1, cfg);
        build_nodes(t2, &mut ws.nodes2, cfg);
        let mut rejected = false;
        // Forward tables first: their final cell is a lower bound on TED.
        for f in [0usize, 2] {
            let on = if f == 0 { cfg.postorder } else { cfg.preorder };
            if !on {
                continue;
            }
            let (d, c) = sed_table(&mut ws.tabs[f], &ws.nodes1[f], &ws.nodes2[f], ku, cfg.structural);
            ws.counters.sed_cells += c;
            if d as i32 > k {
                rejected = true;
                break;
            }
        }
        if !rejected {
            for b in [1usize, 3] {
                let on = if b == 1 { cfg.postorder } else { cfg.preorder };
                if !on {
                    continue;
                }
                let (_, c) = sed_table(&mut ws.tabs[b], &ws.nodes1[b], &ws.nodes2[b], ku, cfg.structural);
                ws.counters.sed_cells += c;
            }
        }
        if let Some(t0) = t0 {
            ws.counters.sed_ns += t0.elapsed().as_nanos() as u64;
        }
        if rejected {
            ws.counters.sed_rejects += 1;
            return false;
        }
    }

    if cfg.cell_budget && cfg.postorder {
        let t0 = ws.time_sed.then(Instant::now);
        let (n1u, n2u) = (n1 as usize, n2 as usize);
        ws.cor_lo.clear();
        ws.cor_hi.clear();
        let (f, g) = (&ws.tabs[0], &ws.tabs[1]);
        let (up, dn) = ukkonen_band(n1, n2, k);
        for gi in 0..=n1u {
            let gii = gi as i32;
            let lo_b = 0.max(gii - dn);
            let hi_b = n2.min(gii + up);
            let fbase = gi * w_sed + ku + 1 - gi; // + gj
            let p = n1u - gi;
            let gbase = p * w_sed + n2u + ku + 1 - p; // - gj
            let bad = |gj: i32| f[fbase + gj as usize] as i32 + g[gbase - gj as usize] as i32 > k;
            let (mut lo, mut hi) = (lo_b, hi_b);
            while lo <= hi && bad(lo) {
                lo += 1;
            }
            while hi > lo && bad(hi) {
                hi -= 1;
            }
            ws.cor_lo.push(lo);
            ws.cor_hi.push(hi);
        }
        if let Some(t0) = t0 {
            ws.counters.sed_ns += t0.elapsed().as_nanos() as u64;
        }
    }
    true
}

/// Relevance scan: every node pair of the k-strip whose budget
/// `k - LB_out` is at least the size difference of the two subtrees is
/// relevant; relevant pairs are grouped by keyroot pair into `ws.krs`
/// (top-most relevant nodes of the two left paths and the largest budget),
/// ordered by ascending `(keyroot_1, keyroot_2)`. `post` / `pre` select the
/// string tables used on top of the node-count bound; with `corridor` only
/// the pairs `(x, y)` whose cut `(x + 1, y + 1)` lies in the k-corridor of the
/// postorder strings are examined (a mapping of cost `<= k` containing
/// `x -> y` splits both postorder strings right after `x` and `y`).
#[allow(clippy::too_many_arguments)]
fn scan(
    ws: &mut Workspace,
    t1: &TopDiffIndex,
    t2: &TopDiffIndex,
    k: i32,
    post: bool,
    pre: bool,
    corridor: bool,
    record: bool,
) -> (u64, u64) {
    let (n1, n2) = (t1.tree_size, t2.tree_size);
    let ku = k as usize;
    let w_sed = 2 * ku + 3;
    let n2u = n2 as usize;
    if ws.stamp.len() < n2u {
        ws.stamp.resize(n2u, 0);
        ws.slot.resize(n2u, 0);
    }
    ws.krs.clear();
    if record {
        ws.rel.clear();
    }
    let (up, dn) = ukkonen_band(n1, n2, k);
    let mut strip_pairs = 0u64;
    let mut relevant_pairs = 0u64;
    {
        let (post_f, post_b, pre_f, pre_b) = (&ws.tabs[0], &ws.tabs[1], &ws.tabs[2], &ws.tabs[3]);
        let (cor_lo, cor_hi) = (&ws.cor_lo, &ws.cor_hi);
        let size2 = &t2.postl_to_size[..];
        let depth2 = &t2.postl_to_depth[..];
        let kr2 = &t2.postl_to_kr_ancestor[..];
        debug_assert!(t1.list_kr.windows(2).all(|p| p[0] < p[1]));
        for &kx in &t1.list_kr {
            if ws.epoch == u32::MAX {
                ws.stamp.fill(0);
                ws.epoch = 0;
            }
            ws.epoch += 1;
            let epoch = ws.epoch;
            let group_start = ws.krs.len();
            let mut x = kx;
            while x >= 0 {
                let sx = t1.postl_to_size[x as usize];
                let ax = t1.postl_to_depth[x as usize];
                let lx = x + 1 - sx;
                let rx = n1 - x - 1 - ax;
                // Strip: |y - x| = |Δ(left + desc)| and |(y - x) - (n2 - n1)| =
                // |Δ(anc + right)| must sum to <= k.
                let mut ylo = 0.max(x - dn);
                let mut yhi = (n2 - 1).min(x + up);
                if corridor {
                    ylo = ylo.max(cor_lo[x as usize + 1] - 1);
                    yhi = yhi.min(cor_hi[x as usize + 1] - 1);
                }
                if ylo <= yhi {
                    strip_pairs += (yhi - ylo + 1) as u64;
                }
                // Row bases of the four tables for this x (cell (i, j) is at
                // i * w + (j + k + 1 - i)).
                let base = |i: i32| (i as usize) * w_sed + ku + 1 - i as usize;
                let b_post_f = base(lx); // + ly
                let b_post_b = base(n1 - x - 1); // + (n2 - y - 1)
                let b_pre_f = base(ax + lx); // + (ay + ly)
                let b_pre_b = base(rx); // + ry
                let mut y = ylo;
                while y <= yhi {
                    let yu = y as usize;
                    let sy = size2[yu];
                    let ay = depth2[yu];
                    let ly = y + 1 - sy;
                    let ry = n2 - y - 1 - ay;
                    let inside = (sx - sy).abs();
                    let mut out = (lx - ly).abs() + (ax - ay).abs() + (rx - ry).abs();
                    y += 1;
                    if out + inside > k {
                        continue;
                    }
                    // All four lookups are inside their bands because the
                    // node-count bound above is <= k.
                    if post {
                        let v = post_f[b_post_f + ly as usize] as i32
                            + post_b[b_post_b + (n2u - 1 - yu)] as i32;
                        out = out.max(v);
                    }
                    if pre {
                        let v = pre_f[b_pre_f + (ay + ly) as usize] as i32
                            + pre_b[b_pre_b + ry as usize] as i32;
                        out = out.max(v);
                    }
                    if out + inside > k {
                        continue;
                    }
                    relevant_pairs += 1;
                    if record {
                        ws.rel.push((x as u32, yu as u32));
                    }
                    let e = k - out;
                    let ky = kr2[yu];
                    let kyu = ky as usize;
                    if ws.stamp[kyu] != epoch {
                        ws.stamp[kyu] = epoch;
                        ws.slot[kyu] = ws.krs.len() as u32;
                        ws.krs.push(KrEntry { ky, x_l: x, y_l: yu as i32, e });
                    } else {
                        let ent = &mut ws.krs[ws.slot[kyu] as usize];
                        // x only descends along the left path, so x_l is final.
                        if yu as i32 > ent.y_l {
                            ent.y_l = yu as i32;
                        }
                        if e > ent.e {
                            ent.e = e;
                        }
                    }
                }
                x = t1.postl_to_lch[x as usize];
            }
            // Keyroots of t1 are visited in ascending order; order the
            // partners of this one.
            ws.krs[group_start..].sort_unstable_by_key(|ent| ent.ky);
        }
    }
    (strip_pairs, relevant_pairs)
}


/// Second pass of the adaptive mode: re-evaluates the pairs recorded by the
/// node-count scan (`ws.rel`, grouped by keyroot of t1 in ascending order)
/// with the string budgets and rebuilds `ws.krs`. Returns the number of
/// relevant pairs.
fn rescan(ws: &mut Workspace, t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32, post: bool, pre: bool) -> u64 {
    let (n1, n2) = (t1.tree_size, t2.tree_size);
    let ku = k as usize;
    let w_sed = 2 * ku + 3;
    let n2u = n2 as usize;
    let rel = std::mem::take(&mut ws.rel);
    ws.krs.clear();
    let (post_f, post_b, pre_f, pre_b) = (&ws.tabs[0], &ws.tabs[1], &ws.tabs[2], &ws.tabs[3]);
    let base = |i: i32| (i as usize) * w_sed + ku + 1 - i as usize;
    let mut relevant = 0u64;
    let (mut last_x, mut cur_kx, mut group_start, mut epoch) = (-1i32, -1i32, 0usize, 0u32);
    let (mut sx, mut ax, mut lx, mut rx) = (0, 0, 0, 0);
    let (mut b_post_f, mut b_post_b, mut b_pre_f, mut b_pre_b) = (0, 0, 0, 0);
    for &(xu, yu) in &rel {
        let x = xu as i32;
        if x != last_x {
            last_x = x;
            sx = t1.postl_to_size[xu as usize];
            ax = t1.postl_to_depth[xu as usize];
            lx = x + 1 - sx;
            rx = n1 - x - 1 - ax;
            b_post_f = base(lx);
            b_post_b = base(n1 - x - 1);
            b_pre_f = base(ax + lx);
            b_pre_b = base(rx);
            let kx = t1.postl_to_kr_ancestor[xu as usize];
            if kx != cur_kx {
                cur_kx = kx;
                ws.krs[group_start..].sort_unstable_by_key(|ent| ent.ky);
                group_start = ws.krs.len();
                if ws.epoch == u32::MAX {
                    ws.stamp.fill(0);
                    ws.epoch = 0;
                }
                ws.epoch += 1;
                epoch = ws.epoch;
            }
        }
        let yu = yu as usize;
        let y = yu as i32;
        let sy = t2.postl_to_size[yu];
        let ay = t2.postl_to_depth[yu];
        let ly = y + 1 - sy;
        let ry = n2 - y - 1 - ay;
        let inside = (sx - sy).abs();
        let mut out = (lx - ly).abs() + (ax - ay).abs() + (rx - ry).abs();
        if post {
            let v = post_f[b_post_f + ly as usize] as i32 + post_b[b_post_b + (n2u - 1 - yu)] as i32;
            out = out.max(v);
        }
        if pre {
            let v = pre_f[b_pre_f + (ay + ly) as usize] as i32 + pre_b[b_pre_b + ry as usize] as i32;
            out = out.max(v);
        }
        if out + inside > k {
            continue;
        }
        relevant += 1;
        let e = k - out;
        let ky = t2.postl_to_kr_ancestor[yu];
        let kyu = ky as usize;
        if ws.stamp[kyu] != epoch {
            ws.stamp[kyu] = epoch;
            ws.slot[kyu] = ws.krs.len() as u32;
            ws.krs.push(KrEntry { ky, x_l: x, y_l: y, e });
        } else {
            let ent = &mut ws.krs[ws.slot[kyu] as usize];
            if y > ent.y_l {
                ent.y_l = y;
            }
            if e > ent.e {
                ent.e = e;
            }
        }
    }
    ws.krs[group_start..].sort_unstable_by_key(|ent| ent.ky);
    ws.rel = rel;
    relevant
}

/// Postorder string tables and their k-corridor, for the per-cell budgets.
#[derive(Clone, Copy)]
struct CellTabs<'a> {
    f: &'a [u16],
    g: &'a [u16],
    cor_lo: &'a [i32],
    cor_hi: &'a [i32],
}

/// Forest-distance DP for the subtrees rooted at `x` and `y` (both the top of
/// a left path) with band `e`: computes `fd(i, j)`, the distance between the
/// first `i` postorder nodes of `T1_x` and the first `j` of `T2_y`, exactly if
/// it is `<= e` (and within the cell budget) and as `INF` otherwise, and stores
/// the subtree distances of all left-path pairs with such a value in `td`.
/// Returns the number of cells computed.
///
/// With `cell_tabs` a row is restricted to the k-corridor of the postorder
/// strings and a cell is cut off at `k - F(x_off, y_off) - G(x_off + i, y_off + j)`:
/// the cost left of the two subtrees plus the cost after the two forest
/// prefixes, in postorder, is spent outside the cell (see the docs).
///
/// Rows are written lazily: `rng[i]` is the inclusive column range of row `i`
/// that holds valid data (`lo > hi`: nothing). A read outside it means `INF`.
/// Rows `i <= e + 1` always start at column 0 (the "delete everything" cell).
#[allow(clippy::too_many_arguments)]
fn tree_dist(
    td: &mut [u16],
    fd: &mut [u16],
    rng: &mut Vec<(u32, u32)>,
    t1: &TopDiffIndex,
    t2: &TopDiffIndex,
    x: i32,
    y: i32,
    k: i32,
    e: i32,
    cell_tabs: Option<CellTabs>,
) -> u64 {
    let xs = t1.postl_to_size[x as usize] as usize;
    let ys = t2.postl_to_size[y as usize] as usize;
    let x_off = x as usize + 1 - xs; // postorder id of local node i (1-based) = i - 1 + x_off
    let y_off = y as usize + 1 - ys;
    let eu = e as usize;
    let ku = k as usize;
    let w_td = 2 * ku + 1;
    // fd cell (i, j), |i - j| <= e + 1, at i * w + (j + e + 1 - i)
    let w = 2 * eu + 3;
    let size1 = &t1.postl_to_size[x_off..x_off + xs];
    let size2 = &t2.postl_to_size[y_off..y_off + ys];
    let lab1 = &t1.postl_to_label_id[x_off..x_off + xs];
    let lab2 = &t2.postl_to_label_id[y_off..y_off + ys];
    let mut cells = 0u64;

    // Per-cell budgets. `b0` = k - (string distance of the postorder prefixes
    // left of the two subtrees); the backward table is stored reversed: cell
    // (p, q) = distance of the suffixes of lengths p and q.
    let w_sed = 2 * ku + 3;
    let (n1, n2) = (t1.tree_size as usize, t2.tree_size as usize);
    let (gtab, b0, cor_lo, cor_hi) = match cell_tabs {
        Some(c) => {
            debug_assert!(x_off.abs_diff(y_off) <= ku);
            let b0 = k - c.f[x_off * w_sed + (y_off + ku + 1 - x_off)] as i32;
            (c.g, b0, &c.cor_lo[x_off..], &c.cor_hi[x_off..])
        }
        None => (&[][..], 0, &[][..], &[][..]),
    };
    let use_cells = cell_tabs.is_some();
    let qbase = n2 - y_off; // suffix length after the first j forest nodes = qbase - j

    // Row 0: fd(0, j) = j for j <= e.
    rng.clear();
    let r0 = ys.min(eu);
    for j in 0..=r0 {
        fd[j + eu + 1] = j as u16;
    }
    rng.push((0, r0 as u32));

    for i in 1..=xs {
        let rb = i * w + eu + 1; // cell (i, j) is at rb + j - i
        // Columns to compute: e-strip, clamped to the corridor.
        let mut a = if i > eu { i - eu } else { 1 };
        let mut b = ys.min(i + eu);
        let mut grow = 0usize;
        if use_cells {
            let lo = cor_lo[i] - y_off as i32;
            let hi = cor_hi[i] - y_off as i32;
            if lo > hi || hi < a as i32 || lo > b as i32 {
                a = 1;
                b = 0;
            } else {
                a = a.max(lo.max(0) as usize);
                b = b.min(hi as usize);
            }
            let p = n1 - x_off - i;
            grow = p * w_sed + qbase + ku + 1 - p; // G(x_off + i, y_off + j) at grow - j
        }
        let low_row = i <= eu + 1;
        if low_row {
            fd[rb - i] = if i <= eu { i as u16 } else { INF }; // (i, 0)
        }
        if a > b {
            rng.push(if low_row { (0, 0) } else { (1, 0) });
            continue;
        }
        // Left neighbour of the first computed cell.
        let lo_w = if low_row {
            fd[rb + 1 - i..rb + a - i].fill(INF);
            0
        } else {
            fd[rb + a - 1 - i] = INF;
            a - 1
        };
        // Make row i - 1 cover the columns [a - 1, b] read as `up` / `diag`.
        {
            let pb = rb - w + 1; // cell (i - 1, j) is at pb + j - i
            let (plo, phi) = rng[i - 1];
            let (mut plo, mut phi) = (plo as usize, phi as usize);
            if plo > phi {
                fd[pb + a - 1 - i..=pb + b - i].fill(INF);
                plo = a - 1;
                phi = b;
            } else {
                if a - 1 < plo {
                    fd[pb + a - 1 - i..pb + plo - i].fill(INF);
                    plo = a - 1;
                }
                if b > phi {
                    fd[pb + phi + 1 - i..=pb + b - i].fill(INF);
                    phi = b;
                }
            }
            rng[i - 1] = (plo as u32, phi as u32);
        }
        let gx = i - 1 + x_off;
        let i_forest = i - size1[i - 1] as usize;
        let l1 = lab1[i - 1];
        let (flo, fhi) = rng[i_forest];
        let (flo, fhi) = (flo as usize, fhi as usize);
        let fb = i_forest * w + eu + 1 - i_forest; // cell (i_forest, j) at fb + j
        let tb = gx * w_td + ku - gx; // td(gx, gy) at tb + gy
        cells += (b - a + 1) as u64;
        let mut left = fd[rb + a - 1 - i];
        for j in a..=b {
            let cur = rb + j - i;
            let mut cut = e;
            if use_cells && PER_CELL_CUT {
                // Inside the corridor the string-table band holds, so the
                // lookup is valid. `cut` may be negative.
                cut = cut.min(b0 - gtab[grow - j] as i32);
            }
            // Candidates that do not depend on the left neighbour first.
            let mut t = fd[cur + 1 - w] + 1; // delete node i
            let j_forest = j - size2[j - 1] as usize;
            let gy = j - 1 + y_off;
            let in_k = gx + ku >= gy && gy + ku >= gx;
            let tree_case = i_forest == 0 && j_forest == 0;
            if tree_case {
                // Both prefixes are whole subtrees (left-path nodes).
                t = t.min(fd[cur - w] + (l1 != lab2[j - 1]) as u16);
            } else if in_k && j_forest >= flo && j_forest <= fhi {
                t = t.min(fd[fb + j_forest] + td[tb + gy]);
            }
            let c = t.min(left + 1); // insert node j
            let keep = c as i32 <= cut;
            if tree_case && keep && in_k {
                td[tb + gy] = c;
            }
            left = if keep { c } else { INF };
            fd[cur] = left;
        }
        rng.push((lo_w as u32, b as u32));
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{idx, random_tree, ref_ted, ref_tree, Lcg};
    use tree_parsing::LabelDict;

    const fn cfg(preorder: bool, postorder: bool, structural: bool, cell_budget: bool) -> BudgetConfig {
        BudgetConfig { preorder, postorder, structural, cell_budget, adaptive: false }
    }

    const CONFIGS: [BudgetConfig; 11] = [
        BudgetConfig::TRIVIAL,
        BudgetConfig::SED,
        BudgetConfig::SED_ALL,
        BudgetConfig { structural: true, ..BudgetConfig::SED },
        BudgetConfig { adaptive: true, ..BudgetConfig::SED },
        cfg(true, false, true, false),
        cfg(false, true, true, false),
        cfg(true, true, false, false),
        cfg(true, true, false, true),
        cfg(false, true, false, true),
        BudgetConfig { adaptive: true, ..cfg(true, true, false, false) },
    ];

    /// All configurations, both directions, every k from 0 to past the distance.
    fn check_pair(ws: &mut Workspace, s1: &str, s2: &str, want: i32, kmax: i32) -> usize {
        let mut ld = LabelDict::new();
        let a = idx(s1, &mut ld);
        let b = idx(s2, &mut ld);
        let mut checked = 0;
        for k in 0..=kmax {
            let expected = if want <= k { want } else { k + 1 };
            assert_eq!(ted_k(&a, &b, k), expected, "foundation s1={s1} s2={s2} k={k}");
            for cfg in CONFIGS {
                let got = ted_k_budget(ws, &a, &b, k, cfg);
                assert_eq!(got, expected, "{cfg:?} s1={s1} s2={s2} k={k} ref={want}");
                let got = ted_k_budget(ws, &b, &a, k, cfg);
                assert_eq!(got, expected, "{cfg:?} swapped s1={s1} s2={s2} k={k} ref={want}");
                checked += 2;
            }
        }
        checked
    }

    fn ref_dist(s1: &str, s2: &str) -> i32 {
        ref_ted(&ref_tree(s1), &ref_tree(s2))
    }

    #[test]
    fn differential_random_small_trees() {
        let mut rng = Lcg(0x5eed_0003_cafe_f00d);
        let mut ws = Workspace::new();
        let mut checked = 0usize;
        for round in 0..4000 {
            let alpha = 1 + round % 3;
            let n1 = 1 + rng.range(13);
            let n2 = 1 + rng.range(13);
            let s1 = random_tree(&mut rng, n1, alpha);
            let s2 = random_tree(&mut rng, n2, alpha);
            let want = ref_dist(&s1, &s2);
            checked += check_pair(&mut ws, &s1, &s2, want, want + 2);
        }
        assert!(checked > 100_000, "checked only {checked}");
        assert!(ws.counters.sed_rejects > 0 && ws.counters.subproblems > 0);
    }

    /// Bracket string -> (label, children) nodes and back, for perturbation.
    #[derive(Clone)]
    struct N {
        label: u8,
        ch: Vec<N>,
    }

    fn parse(s: &str) -> N {
        fn go(b: &[u8], pos: &mut usize) -> N {
            assert_eq!(b[*pos], b'{');
            let label = b[*pos + 1];
            *pos += 2;
            let mut ch = Vec::new();
            while b[*pos] == b'{' {
                ch.push(go(b, pos));
            }
            *pos += 1;
            N { label, ch }
        }
        go(s.as_bytes(), &mut 0)
    }

    fn emit(n: &N, out: &mut String) {
        out.push('{');
        out.push(n.label as char);
        for c in &n.ch {
            emit(c, out);
        }
        out.push('}');
    }

    fn count(n: &N) -> usize {
        1 + n.ch.iter().map(count).sum::<usize>()
    }

    /// One random edit operation (rename / delete a non-root node / insert a
    /// node above a run of consecutive children) at a random position.
    fn perturb(n: &mut N, rng: &mut Lcg, alpha: usize) {
        fn nth<'a>(n: &'a mut N, i: &mut usize) -> Option<&'a mut N> {
            if *i == 0 {
                return Some(n);
            }
            *i -= 1;
            for c in n.ch.iter_mut() {
                if let Some(r) = nth(c, i) {
                    return Some(r);
                }
            }
            None
        }
        let mut target = rng.range(count(n));
        let node = nth(n, &mut target).unwrap();
        match rng.range(3) {
            0 => node.label = b'a' + rng.range(alpha) as u8,
            1 => {
                // delete a random child of `node` (its children move up)
                if !node.ch.is_empty() {
                    let c = rng.range(node.ch.len());
                    let removed = node.ch.remove(c);
                    for (o, g) in removed.ch.into_iter().enumerate() {
                        node.ch.insert(c + o, g);
                    }
                }
            }
            _ => {
                // insert a new child adopting children [lo, hi)
                let lo = rng.range(node.ch.len() + 1);
                let hi = lo + rng.range(node.ch.len() - lo + 1);
                let adopted: Vec<N> = node.ch.drain(lo..hi).collect();
                node.ch.insert(lo, N { label: b'a' + rng.range(alpha) as u8, ch: adopted });
            }
        }
    }

    #[test]
    fn differential_perturbed_copies() {
        let mut rng = Lcg(0x0bad_5eed_1234_0003);
        let mut ws = Workspace::new();
        let mut checked = 0usize;
        for round in 0..1500 {
            let alpha = 1 + round % 4;
            let n = 2 + rng.range(13);
            let s1 = random_tree(&mut rng, n, alpha);
            let mut t = parse(&s1);
            let edits = 1 + rng.range(5);
            for _ in 0..edits {
                perturb(&mut t, &mut rng, alpha);
            }
            let mut s2 = String::new();
            emit(&t, &mut s2);
            let want = ref_dist(&s1, &s2);
            assert!(want <= edits as i32);
            checked += check_pair(&mut ws, &s1, &s2, want, want + 2);
        }
        assert!(checked > 40_000, "checked only {checked}");
    }

    fn chain(labels: &[u8]) -> String {
        let mut s = String::new();
        for &l in labels {
            s.push('{');
            s.push(l as char);
        }
        s.push_str(&"}".repeat(labels.len()));
        s
    }

    fn star(labels: &[u8]) -> String {
        let mut s = format!("{{{}", labels[0] as char);
        for &l in &labels[1..] {
            s.push_str(&format!("{{{}}}", l as char));
        }
        s.push('}');
        s
    }

    /// Spine with one leaf hanging off every spine node; `left` puts the leaf
    /// before the rest of the spine (right comb: long RIGHT path, every spine
    /// node is a keyroot) or after it (left comb: long LEFT path).
    fn comb(labels: &[u8], left: bool) -> String {
        fn go(labels: &[u8], left: bool, out: &mut String) {
            out.push('{');
            out.push(labels[0] as char);
            if labels.len() >= 3 {
                if left {
                    out.push_str(&format!("{{{}}}", labels[1] as char));
                    go(&labels[2..], left, out);
                } else {
                    go(&labels[2..], left, out);
                    out.push_str(&format!("{{{}}}", labels[1] as char));
                }
            } else if labels.len() == 2 {
                out.push_str(&format!("{{{}}}", labels[1] as char));
            }
            out.push('}');
        }
        let mut s = String::new();
        go(labels, left, &mut s);
        s
    }

    #[test]
    fn differential_left_path_shapes() {
        let mut rng = Lcg(0x1eaf_0003_abcd_9876);
        let mut ws = Workspace::new();
        let mut checked = 0usize;
        let shape = |kind: usize, labels: &[u8]| match kind {
            0 => chain(labels),
            1 => star(labels),
            2 => comb(labels, true),
            _ => comb(labels, false),
        };
        for round in 0..2500 {
            let alpha = 1 + round % 3;
            let n1 = 1 + rng.range(12);
            let n2 = 1 + rng.range(12);
            let l1: Vec<u8> = (0..n1).map(|_| b'a' + rng.range(alpha) as u8).collect();
            let l2: Vec<u8> = (0..n2).map(|_| b'a' + rng.range(alpha) as u8).collect();
            let s1 = shape(rng.range(4), &l1);
            // the second tree: another shape, a perturbed copy of the first,
            // or a random tree
            let s2 = match rng.range(4) {
                0 | 1 => shape(rng.range(4), &l2),
                2 => {
                    let mut t = parse(&s1);
                    for _ in 0..1 + rng.range(4) {
                        perturb(&mut t, &mut rng, alpha);
                    }
                    let mut s = String::new();
                    emit(&t, &mut s);
                    s
                }
                _ => random_tree(&mut rng, n2, alpha),
            };
            let want = ref_dist(&s1, &s2);
            checked += check_pair(&mut ws, &s1, &s2, want, want + 2);
        }
        assert!(checked > 100_000, "checked only {checked}");
    }

    /// k == TED and k == TED - 1 are the thresholds at which a budget that is
    /// one too small shows up (this is where the upstream top-pair budget
    /// returned k + 1 for TED == k)
    #[test]
    fn boundary_k_equals_distance() {
        let mut rng = Lcg(0x7777_0003);
        let mut ws = Workspace::new();
        let mut hits = 0;
        for _ in 0..3000 {
            let n1 = 4 + rng.range(10);
            let n2 = 4 + rng.range(10);
            let s1 = random_tree(&mut rng, n1, 2);
            let s2 = random_tree(&mut rng, n2, 2);
            let want = ref_dist(&s1, &s2);
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            for cfg in CONFIGS {
                assert_eq!(ted_k_budget(&mut ws, &a, &b, want, cfg), want, "{cfg:?} {s1} {s2}");
                if want > 0 {
                    assert_eq!(ted_k_budget(&mut ws, &a, &b, want - 1, cfg), want, "{cfg:?} {s1} {s2}");
                }
            }
            hits += 1;
        }
        assert_eq!(hits, 3000);
    }

    #[test]
    fn large_k_and_empty() {
        let mut ws = Workspace::new();
        let mut ld = LabelDict::new();
        let a = idx("{a{b}{c}}", &mut ld);
        let b = idx("{a{b{d}}{c}}", &mut ld);
        assert_eq!(ted_k_sed(&mut ws, &a, &b, 1_000_000), 1);
        assert_eq!(ted_k_ws(&mut ws, &a, &b, i32::MAX / 4), 1);
        assert_eq!(ted_k_sed(&mut ws, &a, &b, 0), 1);
        assert_eq!(ted_k_sed(&mut ws, &a, &a, 0), 0);
    }

    /// Workspace reuse across pairs of very different sizes and k must not
    /// leak state: interleave big and small problems and compare with fresh
    /// workspaces.
    #[test]
    fn workspace_reuse_is_stateless() {
        let mut rng = Lcg(0x4242_0003);
        let mut ws = Workspace::new();
        for round in 0..400 {
            let n1 = 1 + rng.range(if round % 2 == 0 { 60 } else { 6 });
            let n2 = 1 + rng.range(if round % 3 == 0 { 60 } else { 6 });
            let s1 = random_tree(&mut rng, n1, 3);
            let s2 = random_tree(&mut rng, n2, 3);
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            let k = rng.range(40) as i32;
            let want = ted_k(&a, &b, k);
            for cfg in CONFIGS {
                assert_eq!(ted_k_budget(&mut ws, &a, &b, k, cfg), want, "{cfg:?} {s1} {s2} k={k}");
                assert_eq!(ted_k_budget(&mut Workspace::new(), &a, &b, k, cfg), want);
            }
        }
    }

    /// Medium-sized trees (too big for the brute-force reference): the new
    /// verifier must agree with the foundation for a range of k.
    #[test]
    fn differential_medium_vs_foundation() {
        let mut rng = Lcg(0x9999_0003);
        let mut ws = Workspace::new();
        for round in 0..300 {
            let alpha = 2 + round % 4;
            let n = 20 + rng.range(60);
            let s1 = random_tree(&mut rng, n, alpha);
            let s2 = if round % 2 == 0 {
                let mut t = parse(&s1);
                for _ in 0..1 + rng.range(12) {
                    perturb(&mut t, &mut rng, alpha);
                }
                let mut s = String::new();
                emit(&t, &mut s);
                s
            } else {
                let n2 = (n as i64 + rng.range(9) as i64 - 4).max(1) as usize;
                random_tree(&mut rng, n2, alpha)
            };
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            let exact = ted_k(&a, &b, 200);
            for k in [0, 1, 2, 3, 5, 8, 12, exact - 1, exact, exact + 1, 40] {
                if k < 0 {
                    continue;
                }
                let want = if exact <= k { exact } else { k + 1 };
                for cfg in CONFIGS {
                    assert_eq!(ted_k_budget(&mut ws, &a, &b, k, cfg), want, "{cfg:?} {s1} {s2} k={k}");
                }
            }
        }
    }

    /// The adaptive mode must exercise both of its paths (tables skipped /
    /// tables built + rescan of the recorded pairs) and agree with the
    /// foundation on both.
    #[test]
    fn adaptive_paths_both_exercised() {
        let mut rng = Lcg(0xada9_0003);
        let adaptive = BudgetConfig { adaptive: true, ..BudgetConfig::SED };
        let adaptive_all = BudgetConfig { adaptive: true, ..BudgetConfig::SED_ALL };
        // default ratio / always build (rescan path on every call) / never build
        let mut wss = [Workspace::new(), Workspace::new(), Workspace::new()];
        wss[1].adaptive_ratio = Some(0);
        wss[2].adaptive_ratio = Some(u64::MAX);
        for round in 0..2000 {
            let n1 = 1 + rng.range(if round % 2 == 0 { 30 } else { 90 });
            let n2 = (n1 as i64 + rng.range(11) as i64 - 5).max(1) as usize;
            let s1 = random_tree(&mut rng, n1, 2 + round % 3);
            let s2 = random_tree(&mut rng, n2, 2 + round % 3);
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            let k = rng.range(if round % 4 < 2 { 12 } else { 90 }) as i32;
            let want = ted_k(&a, &b, k);
            for ws in wss.iter_mut() {
                assert_eq!(ted_k_budget(ws, &a, &b, k, adaptive), want, "{s1} {s2} k={k}");
                assert_eq!(ted_k_budget(ws, &a, &b, k, adaptive_all), want, "all {s1} {s2} k={k}");
            }
        }
        let c = wss[0].counters;
        assert!(c.sed_skipped > 100, "tables skipped only {} times", c.sed_skipped);
        assert!(c.calls - c.sed_skipped > 100, "tables built only {} times", c.calls - c.sed_skipped);
        assert_eq!(wss[1].counters.sed_skipped, 0);
        assert_eq!(wss[2].counters.sed_skipped, wss[2].counters.calls);
        assert_eq!(wss[2].counters.sed_cells, 0);
    }

    /// The SED budgets must never do MORE forest-DP work than the node-count
    /// budgets (same relevance order, pointwise smaller budgets).
    #[test]
    fn sed_budgets_never_add_dp_work() {
        let mut rng = Lcg(0x1357_0003);
        for _ in 0..300 {
            let n = 5 + rng.range(40);
            let s1 = random_tree(&mut rng, n, 3);
            let n2 = 5 + rng.range(40);
            let s2 = random_tree(&mut rng, n2, 3);
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            let k = rng.range(30) as i32;
            let (mut w0, mut w1) = (Workspace::new(), Workspace::new());
            ted_k_ws(&mut w0, &a, &b, k);
            ted_k_budget(&mut w1, &a, &b, k, BudgetConfig::SED_ALL);
            assert!(w1.counters.relevant_pairs <= w0.counters.relevant_pairs);
            assert!(w1.counters.subproblems <= w0.counters.subproblems);
            assert!(w1.counters.fd_cells <= w0.counters.fd_cells);
        }
    }
}
