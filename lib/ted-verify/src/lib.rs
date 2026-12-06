//! Exact bounded tree edit distance (unit costs) via the Touzet KR-set
//! algorithm ("TopDiff"), ported from the sibling `tree_similarity_extension`
//! project and adapted to this workspace (`i32` label ids, `indextree` arenas).
//!
//! Entry points: [`TopDiffIndex::from_tree`] (per-tree preprocessing, reusable
//! across many pairs) and [`ted_k`] (bounded distance for one pair).

use rustc_hash::FxHashMap;
use tree_parsing::{LabelId, ParsedTree};

pub mod sed_budget;
pub use sed_budget::{ted_k_budget, ted_k_sed, ted_k_ws, BudgetConfig, Counters, Workspace};

/// Postorder-indexed arrays of one tree (equivalent of C++
/// `node::TreeIndexTouzetKRSet`). All vectors are indexed by left-to-right
/// POSTORDER id (`0..tree_size`).
///
/// Invariants:
///   * `postl_to_label_id`: the tree's `LabelId`s
///   * `postl_to_size`: subtree node count; leaf == 1
///   * `postl_to_depth`: root depth == 0
///   * `postl_to_lch`: leftmost-child postorder id; LEAF == -1
///   * `list_kr`: postorder ids of keyroots (non-first children + root); order irrelevant
///   * `postl_to_kr_ancestor`: nearest keyroot ancestor postorder id
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopDiffIndex {
    pub tree_size: i32,
    pub postl_to_label_id: Vec<LabelId>,
    pub postl_to_size: Vec<i32>,
    pub postl_to_depth: Vec<i32>,
    pub postl_to_lch: Vec<i32>,
    pub postl_to_kr_ancestor: Vec<i32>,
    pub list_kr: Vec<i32>,
}

impl TopDiffIndex {
    /// Builds the index from a parsed tree. Iterative (no recursion), so deep
    /// trees cannot overflow the stack. The root is the first node of the arena
    /// (as everywhere else in this workspace). An empty arena gives an empty index.
    pub fn from_tree(tree: &ParsedTree) -> Self {
        use indextree::NodeEdge;

        let n = tree.count();
        let mut postl_to_label_id: Vec<LabelId> = vec![0; n];
        let mut postl_to_size = vec![0i32; n];
        let mut postl_to_depth = vec![0i32; n];
        let mut postl_to_lch = vec![-1i32; n];
        let mut list_kr: Vec<i32> = Vec::new();

        struct Frame {
            first_child: i32,
            size_acc: i32,
            n_children: u32,
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut next_postorder: i32 = 0;

        if let Some(root) = tree.iter().next().and_then(|r| tree.get_node_id(r)) {
            for edge in root.traverse(tree) {
                match edge {
                    NodeEdge::Start(_) => stack.push(Frame {
                        first_child: -1,
                        size_acc: 0,
                        n_children: 0,
                    }),
                    NodeEdge::End(nid) => {
                        let f = stack.pop().expect("unbalanced traversal");
                        let post = next_postorder;
                        let size = f.size_acc + 1;
                        postl_to_label_id[post as usize] = *tree.get(nid).unwrap().get();
                        postl_to_size[post as usize] = size;
                        postl_to_depth[post as usize] = stack.len() as i32;
                        postl_to_lch[post as usize] = f.first_child;
                        next_postorder += 1;
                        if let Some(parent) = stack.last_mut() {
                            parent.size_acc += size;
                            if parent.n_children == 0 {
                                parent.first_child = post;
                            } else {
                                // Non-first children are keyroots.
                                list_kr.push(post);
                            }
                            parent.n_children += 1;
                        }
                    }
                }
            }
            // The root is the last keyroot.
            list_kr.push(next_postorder - 1);
        }

        // Nearest keyroot ancestor: walk the left path (lch chain) from each keyroot.
        let mut postl_to_kr_ancestor = vec![0i32; n];
        for &i in &list_kr {
            let mut l = i;
            while l >= 0 {
                postl_to_kr_ancestor[l as usize] = i;
                l = postl_to_lch[l as usize];
            }
        }

        Self {
            tree_size: n as i32,
            postl_to_label_id,
            postl_to_size,
            postl_to_depth,
            postl_to_lch,
            postl_to_kr_ancestor,
            list_kr,
        }
    }
}

/// A specialised matrix where only the elements on a diagonal band matter.
/// Port of the C++ `data_structures::BandMatrix<double>` (`include/matrix.h`).
///
/// The backing store is a flat `rows * (2 * band_width + 1)` vector. Accessing
/// `(row, col)` translates the column to `col + band_width - row` (the diagonal
/// shift that reduces memory from `O(n^2)` to `O(n*k)`). Callers must ensure all
/// accessed cells are within the band, exactly as in the C++ version.
#[derive(Debug, Clone)]
pub struct BandMatrix {
    columns: usize,
    band_width: usize,
    data: Vec<f64>,
}

impl BandMatrix {
    /// Mirrors `BandMatrix(rows, band_width)` followed by `fill_with(fill)`.
    /// Backing matrix has `2 * band_width + 1` columns.
    pub fn new(rows: usize, band_width: usize, fill: f64) -> Self {
        let columns = 2 * band_width + 1;
        Self {
            columns,
            band_width,
            data: vec![fill; rows * columns],
        }
    }

    #[inline]
    fn translate(&self, row: usize, col: usize) -> usize {
        // C++: Matrix::at(row, col + band_width_ - row). The column translation
        // can transiently underflow in usize, so compute in isize then index.
        let translated = col as isize + self.band_width as isize - row as isize;
        row * self.columns + translated as usize
    }

    /// `BandMatrix::at(row, col)` for writing.
    #[inline]
    pub fn set(&mut self, row: usize, col: usize, value: f64) {
        let idx = self.translate(row, col);
        self.data[idx] = value;
    }

    /// Mutable reference equivalent to C++ `at(row, col)`. Mirrors the C++ API
    /// surface; the DP uses `set`/`read_at`, so this is exercised only by tests.
    #[allow(dead_code)]
    #[inline]
    pub fn at(&mut self, row: usize, col: usize) -> &mut f64 {
        let idx = self.translate(row, col);
        &mut self.data[idx]
    }

    /// `BandMatrix::read_at(row, col)` — const read.
    #[inline]
    pub fn read_at(&self, row: usize, col: usize) -> f64 {
        let idx = self.translate(row, col);
        self.data[idx]
    }
}

/// Remaining error budget for the subtree pair `(x, y)`.
/// Port of `TEDAlgorithmTouzet::e_budget` (`ted_algorithm_touzet.h:285`).
///
/// `e(x,y) = k - |(|T1|-(x+1)-depth(x)) - (|T2|-(y+1)-depth(y))|`
///            `- |depth(x)-depth(y)| - |((x+1)-|T1_x|) - ((y+1)-|T2_y|)|`
///
/// May return a NEGATIVE value — callers must not clamp (matches the C++ note).
pub fn e_budget(t1: &TopDiffIndex, t2: &TopDiffIndex, x: i32, y: i32, k: i32) -> i32 {
    let x_size = t1.postl_to_size[x as usize];
    let y_size = t2.postl_to_size[y as usize];
    let dx = t1.postl_to_depth[x as usize];
    let dy = t2.postl_to_depth[y as usize];
    let lower_bound = ((t1.tree_size - (x + 1) - dx) - (t2.tree_size - (y + 1) - dy)).abs()
        + (dx - dy).abs()
        + (((x + 1) - x_size) - ((y + 1) - y_size)).abs();
    k - lower_bound
}

/// Largest error budget over all k-relevant node pairs on the left paths of
/// `x_l` and `y_l` (the pairs whose subtree distances the call
/// `tree_dist(x_l, y_l, ..)` produces).
///
/// BUG FIX relative to the upstream C++ / the sibling Rust port: they use
/// `e_budget(x_l, y_l)` of the TOP pair only (see the commented-out `e_max`
/// loop with its TODO in `touzet_kr_set_tree_index_impl.h`). A pair lower on
/// the left paths can have a larger budget than the top pair; with the smaller
/// budget its subtree distance can be cut off although it is needed, so the
/// result becomes `k + 1` for pairs whose true distance is exactly `k`
/// (about 0.2% of the boundary cases on small random trees). Using the maximum
/// restores exactness; cost is bounded by `|path1| * (2k + 1)` per pair and is
/// at most `n1 * (2k + 1)` per `ted_k` call because every node of `t1` lies on
/// exactly one left path.
pub fn e_budget_max(t1: &TopDiffIndex, t2: &TopDiffIndex, x_l: i32, y_l: i32, k: i32) -> i32 {
    let mut best = e_budget(t1, t2, x_l, y_l, k).max(0);
    // Left path of y_l, descending postorder ids.
    let mut ypath: Vec<i32> = Vec::new();
    let mut y = y_l;
    while y >= 0 {
        ypath.push(y);
        y = t2.postl_to_lch[y as usize];
    }
    let mut start = 0usize;
    let mut x = x_l;
    while x >= 0 && best < k {
        // Both paths descend, so the start of the strip window only moves right.
        while start < ypath.len() && ypath[start] > x + k {
            start += 1;
        }
        for &y in &ypath[start..] {
            if y < x - k {
                break;
            }
            if k_relevant(t1, t2, x, y, k) {
                best = best.max(e_budget(t1, t2, x, y, k));
            }
        }
        x = t1.postl_to_lch[x as usize];
    }
    best
}

/// Whether subtrees `T1_x` and `T2_y` are k-relevant.
/// Port of `TEDAlgorithmTouzet::k_relevant` (`ted_algorithm_touzet.h:315`).
///
/// True iff `|(|T1|-(x+1)-depth(x)) - (|T2|-(y+1)-depth(y))| + |depth(x)-depth(y)|`
///          `+ ||T1_x|-|T2_y|| + |((x+1)-|T1_x|) - ((y+1)-|T2_y|)| <= k`.
pub fn k_relevant(t1: &TopDiffIndex, t2: &TopDiffIndex, x: i32, y: i32, k: i32) -> bool {
    let x_size = t1.postl_to_size[x as usize];
    let y_size = t2.postl_to_size[y as usize];
    let dx = t1.postl_to_depth[x as usize];
    let dy = t2.postl_to_depth[y as usize];
    let lower_bound = ((t1.tree_size - (x + 1) - dx) - (t2.tree_size - (y + 1) - dy)).abs()
        + (dx - dy).abs()
        + (x_size - y_size).abs()
        + (((x + 1) - x_size) - ((y + 1) - y_size)).abs();
    lower_bound <= k
}

/// Unit cost model. `del == ins == 1.0`; `ren(a,b) == 0.0` iff label ids match.
#[inline]
fn cost_ren(a: LabelId, b: LabelId) -> f64 {
    if a == b {
        0.0
    } else {
        1.0
    }
}

const COST_DEL: f64 = 1.0;
const COST_INS: f64 = 1.0;

/// Holds the band matrices `td_` / `fd_` and a subproblem counter, mirroring the
/// per-call state of `TEDAlgorithmTouzet`.
pub struct TopDiffState {
    /// Subtree distances, indexed by `(x, y)` postorder ids.
    pub td: BandMatrix,
    /// Subforest distances.
    pub fd: BandMatrix,
    /// Number of inner DP cells touched (diagnostic; mirrors C++ counter).
    pub subproblem_counter: u64,
}

impl TopDiffState {
    /// Equivalent of `init_matrices(t1_size, k)`.
    pub fn new(t1_size: i32, k: i32) -> Self {
        let inf = f64::INFINITY;
        let td = BandMatrix::new(t1_size as usize, k as usize, inf);
        let fd = BandMatrix::new((t1_size + 1) as usize, (k + 1) as usize, inf);
        Self {
            td,
            fd,
            subproblem_counter: 0,
        }
    }

    /// Tree edit distance between subtrees rooted at postorder ids `x` (in `t1`)
    /// and `y` (in `t2`), given remaining error budget `e` and original `k`.
    /// Verbatim port of `TEDAlgorithmTouzet::tree_dist` (`ted_algorithm_touzet.h:163`).
    #[allow(clippy::needless_range_loop)]
    pub fn tree_dist(
        &mut self,
        t1: &TopDiffIndex,
        t2: &TopDiffIndex,
        x: i32,
        y: i32,
        k: i32,
        e: i32,
    ) -> f64 {
        let inf = f64::INFINITY;
        let x_size = t1.postl_to_size[x as usize];
        let y_size = t2.postl_to_size[y as usize];

        // Offsets to translate i and j to postorder ids.
        let x_off = x - x_size;
        let y_off = y - y_size;

        // Helpers to access matrices with i32 indices (BandMatrix takes usize but
        // its translation tolerates transient underflow via isize).
        // For fd_ rows/cols and td_ ids, indices are always >= 0 where written.

        // Initial cases.
        self.fd.set(0, 0, 0.0); // (0,0) always within e-strip.
        let mut j = 1;
        while j <= y_size.min(e) {
            let v = self.fd.read_at(0, (j - 1) as usize) + COST_INS;
            self.fd.set(0, j as usize, v);
            j += 1;
        }
        if e < y_size {
            self.fd.set(0, (e + 1) as usize, inf);
        }

        let mut i = 1;
        while i <= x_size.min(e) {
            let v = self.fd.read_at((i - 1) as usize, 0) + COST_DEL;
            self.fd.set(i as usize, 0, v);
            i += 1;
        }
        if e < x_size {
            self.fd.set((e + 1) as usize, 0, inf);
        }

        let mut candidate_result = inf;

        // General cases.
        for i in 1..=x_size {
            if i - e > 1 {
                self.fd.set(i as usize, (i - e - 1) as usize, inf);
            }
            let i_forest = i - t1.postl_to_size[(i + x_off) as usize];
            let mut j = (1).max(i - e);
            while j <= (i + e).min(y_size) {
                self.subproblem_counter += 1;

                let j_forest = j - t2.postl_to_size[(j + y_off) as usize];

                candidate_result = inf;
                candidate_result = candidate_result
                    .min(self.fd.read_at((i - 1) as usize, j as usize) + COST_DEL);
                candidate_result = candidate_result
                    .min(self.fd.read_at(i as usize, (j - 1) as usize) + COST_INS);

                let mut fd_read = inf;
                if i_forest != 0 || j_forest != 0 {
                    let mut td_read = inf;
                    if ((i + x_off) - (j + y_off)).abs() <= k {
                        td_read = self.td.read_at((i + x_off) as usize, (j + y_off) as usize);
                    }
                    if (0).max(i_forest - e - 1) <= j_forest
                        && j_forest <= (i_forest + e + 1).min(y_size)
                    {
                        fd_read = self.fd.read_at(i_forest as usize, j_forest as usize);
                    }
                    candidate_result = candidate_result.min(fd_read + td_read);
                } else {
                    // Pair of two subtrees.
                    fd_read = self.fd.read_at((i - 1) as usize, (j - 1) as usize)
                        + cost_ren(
                            t1.postl_to_label_id[(i + x_off) as usize],
                            t2.postl_to_label_id[(j + y_off) as usize],
                        );
                    candidate_result = candidate_result.min(fd_read);
                    if candidate_result <= e as f64 && ((i + x_off) - (j + y_off)).abs() <= k {
                        self.td
                            .set((i + x_off) as usize, (j + y_off) as usize, candidate_result);
                    }
                }

                if candidate_result > e as f64 {
                    self.fd.set(i as usize, j as usize, inf);
                } else {
                    self.fd.set(i as usize, j as usize, candidate_result);
                }
                j += 1;
            }
            if i + e < y_size {
                self.fd.set(i as usize, (i + e + 1) as usize, inf);
            }
        }

        if candidate_result > e as f64 {
            return inf;
        }
        candidate_result
    }
}

/// Bounded tree edit distance (unit cost insert/delete/rename) via the Touzet
/// KR-set algorithm.
///
/// Contract (`k >= 0`): returns the exact tree edit distance when it is `<= k`,
/// and exactly `k + 1` otherwise. So `ted_k(a, b, k) <= k` is true iff
/// `TED(a, b) <= k`. For `k` larger than `|t1| + |t2|` (which no distance can
/// exceed) `k` is clamped internally to keep the band matrices small; the
/// result is unaffected. Cost is O(|t1| * k) memory and time-per-pair that
/// grows with `k`, so prefer filtering by size/lower bounds first.
///
/// Port of `TouzetKRSetTreeIndex::ted_k` (`touzet_kr_set_tree_index_impl.cpp:32`).
pub fn ted_k(t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32) -> i32 {
    ted_k_counted(t1, t2, k).0
}

/// [`ted_k`] plus its deterministic work counters: `(distance, keyroot-pair
/// subproblems, forest-distance DP cells)`. Used to compare against
/// [`sed_budget`].
pub fn ted_k_counted(t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32) -> (i32, u64, u64) {
    debug_assert!(k >= 0, "ted_k requires k >= 0");
    if t1.tree_size == 0 || t2.tree_size == 0 {
        let d = t1.tree_size.max(t2.tree_size);
        return (if d <= k { d } else { k + 1 }, 0, 0);
    }
    let k_eff = k.min(t1.tree_size + t2.tree_size);
    let (d, subproblems, cells) = ted_k_clamped(t1, t2, k_eff);
    (if d <= k_eff { d } else { k + 1 }, subproblems, cells)
}

fn ted_k_clamped(t1: &TopDiffIndex, t2: &TopDiffIndex, k: i32) -> (i32, u64, u64) {
    let t1_size = t1.tree_size;
    let t2_size = t2.tree_size;

    // Root pair outside the k-strip (size difference too large) -> infinity.
    if (t1_size - t2_size).abs() > k {
        return (k + 1, 0, 0);
    }

    let mut state = TopDiffState::new(t1_size, k);

    // Map packed keyroot pair -> index into kr_vector.
    let mut kr_pair_to_index: FxHashMap<u64, usize> = FxHashMap::default();
    // Collected (top_x, top_y) pairs.
    let mut kr_vector: Vec<(i32, i32)> = Vec::new();

    // Nested loop over node pairs in the k-strip, in decreasing postorder.
    for x in (0..t1_size).rev() {
        let x_keyroot = t1.postl_to_kr_ancestor[x as usize];
        let mut y = (x + k).min(t2_size - 1);
        let y_low = (0).max(x - k);
        while y >= y_low {
            if k_relevant(t1, t2, x, y, k) {
                let key = ((x_keyroot as u64) << 32) | (t2.postl_to_kr_ancestor[y as usize] as u64);
                match kr_pair_to_index.get(&key) {
                    None => {
                        kr_pair_to_index.insert(key, kr_vector.len());
                        kr_vector.push((x, y));
                    }
                    Some(&idx) => {
                        // Update top_y to the max of current y and stored top_y.
                        if y > kr_vector[idx].1 {
                            kr_vector[idx].1 = y;
                        }
                    }
                }
            }
            y -= 1;
        }
    }

    // Iterate collected pairs backwards and run forest distance.
    for &(x_l, y_l) in kr_vector.iter().rev() {
        let e_max = e_budget_max(t1, t2, x_l, y_l, k);
        let d = state.tree_dist(t1, t2, x_l, y_l, k, e_max);
        state.td.set(x_l as usize, y_l as usize, d);
    }

    let result = state.td.read_at((t1_size - 1) as usize, (t2_size - 1) as usize);
    // Over-bound convention: > k or infinite -> k+1.
    let work = (kr_vector.len() as u64, state.subproblem_counter);
    if !result.is_finite() || result > k as f64 {
        return (k + 1, work.0, work.1);
    }
    (result as i32, work.0, work.1)
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use tree_parsing::{parse_single, LabelDict};

    // ---------- helpers ----------

    /// Parses with a fresh-or-shared dictionary (shared so equal label strings
    /// get equal ids across the two trees of a pair).
    pub(crate) fn idx(s: &str, ld: &mut LabelDict) -> TopDiffIndex {
        TopDiffIndex::from_tree(&parse_single(s.to_string(), ld))
    }

    fn ted(s1: &str, s2: &str, k: i32) -> i32 {
        let mut ld = LabelDict::new();
        let a = idx(s1, &mut ld);
        let b = idx(s2, &mut ld);
        ted_k(&a, &b, k)
    }

    fn sorted(v: &[i32]) -> Vec<i32> {
        let mut v = v.to_vec();
        v.sort_unstable();
        v
    }

    // ---------- obviously-correct reference ----------

    /// Tree as postorder arrays built by an independent tiny recursive parser
    /// (single-char labels, e.g. `{a{b}{c}}`).
    pub(crate) struct RefTree {
        label: Vec<u8>,
        lml: Vec<usize>, // leftmost leaf descendant (postorder id)
    }

    pub(crate) fn ref_tree(s: &str) -> RefTree {
        fn go(b: &[u8], pos: &mut usize, label: &mut Vec<u8>, lml: &mut Vec<usize>) -> usize {
            assert_eq!(b[*pos], b'{');
            let lab = b[*pos + 1];
            *pos += 2;
            let mut first_leaf: Option<usize> = None;
            while b[*pos] == b'{' {
                let l = go(b, pos, label, lml);
                first_leaf.get_or_insert(l);
            }
            assert_eq!(b[*pos], b'}');
            *pos += 1;
            let id = label.len();
            label.push(lab);
            let l = first_leaf.unwrap_or(id);
            lml.push(l);
            l
        }
        let (mut label, mut lml) = (vec![], vec![]);
        let mut pos = 0;
        go(s.as_bytes(), &mut pos, &mut label, &mut lml);
        RefTree { label, lml }
    }

    /// Naive memoised forest distance. A forest is a contiguous postorder
    /// range `[lo, hi)`; removing the rightmost root `r = hi-1` either deletes
    /// it, or matches it with the other forest's rightmost root.
    pub(crate) fn ref_ted(a: &RefTree, b: &RefTree) -> i32 {
        fn fd(
            a: &RefTree,
            b: &RefTree,
            (l1, h1): (usize, usize),
            (l2, h2): (usize, usize),
            memo: &mut HashMap<(usize, usize, usize, usize), i32>,
        ) -> i32 {
            if l1 == h1 {
                return (h2 - l2) as i32;
            }
            if l2 == h2 {
                return (h1 - l1) as i32;
            }
            let key = (l1, h1, l2, h2);
            if let Some(&v) = memo.get(&key) {
                return v;
            }
            let (r1, r2) = (h1 - 1, h2 - 1);
            let del = fd(a, b, (l1, r1), (l2, h2), memo) + 1;
            let ins = fd(a, b, (l1, h1), (l2, r2), memo) + 1;
            // Match the two rightmost roots: their subtrees are [lml, r].
            let (m1, m2) = (a.lml[r1], b.lml[r2]);
            let ren = (a.label[r1] != b.label[r2]) as i32;
            let mat = fd(a, b, (l1, m1), (l2, m2), memo)
                + fd(a, b, (m1, r1), (m2, r2), memo)
                + ren;
            let v = del.min(ins).min(mat);
            memo.insert(key, v);
            v
        }
        let mut memo = HashMap::new();
        fd(a, b, (0, a.label.len()), (0, b.label.len()), &mut memo)
    }

    pub(crate) struct Lcg(pub(crate) u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        pub(crate) fn range(&mut self, n: usize) -> usize {
            self.next() as usize % n
        }
    }

    /// Random tree with exactly `n` nodes: node i>0 gets a random earlier
    /// parent (mix of deep and bushy shapes), labels from `alpha` letters.
    pub(crate) fn random_tree(rng: &mut Lcg, n: usize, alpha: usize) -> String {
        let mut parent = vec![0usize; n];
        for i in 1..n {
            // bias towards the most recent node sometimes to get deep trees
            parent[i] = if rng.range(3) == 0 { i - 1 } else { rng.range(i) };
        }
        let labels: Vec<char> = (0..n).map(|_| (b'a' + rng.range(alpha) as u8) as char).collect();
        let mut children = vec![vec![]; n];
        for i in 1..n {
            children[parent[i]].push(i);
        }
        fn emit(i: usize, ch: &[Vec<usize>], lab: &[char], out: &mut String) {
            out.push('{');
            out.push(lab[i]);
            for &c in &ch[i] {
                emit(c, ch, lab, out);
            }
            out.push('}');
        }
        let mut s = String::new();
        emit(0, &children, &labels, &mut s);
        s
    }

    // ---------- tests ----------

    #[test]
    fn reference_known_values() {
        // sanity-check the reference itself on hand-computed distances
        let d = |a: &str, b: &str| ref_ted(&ref_tree(a), &ref_tree(b));
        assert_eq!(d("{a}", "{a}"), 0);
        assert_eq!(d("{a}", "{b}"), 1);
        assert_eq!(d("{a{b}}", "{a}"), 1);
        assert_eq!(d("{a{b}{c}}", "{x{y}{z}}"), 3);
        // delete b: children c and d move up under a
        assert_eq!(d("{a{b{c}{d}}}", "{a{c}{d}}"), 1);
    }

    #[test]
    fn differential_vs_reference_all_k() {
        let mut rng = Lcg(0xdead_beef_1234_5678);
        let mut checked = 0usize;
        for round in 0..3000 {
            // alphabet size 1..=3 gives many equal labels and many ties
            let alpha = 1 + round % 3;
            let n1 = 1 + rng.range(12);
            let n2 = 1 + rng.range(12);
            let s1 = random_tree(&mut rng, n1, alpha);
            let s2 = random_tree(&mut rng, n2, alpha);
            let want = ref_ted(&ref_tree(&s1), &ref_tree(&s2));
            let mut ld = LabelDict::new();
            let a = idx(&s1, &mut ld);
            let b = idx(&s2, &mut ld);
            for k in 0..=(n1 + n2) as i32 {
                let got = ted_k(&a, &b, k);
                let expected = if want <= k { want } else { k + 1 };
                assert_eq!(got, expected, "s1={s1} s2={s2} k={k} ref={want}");
                checked += 1;
            }
            // symmetric direction and an oversized k
            assert_eq!(ted_k(&b, &a, 100), want, "swap s1={s1} s2={s2}");
        }
        assert!(checked > 30_000, "checked only {checked}");
    }

    #[test]
    fn identical_and_self_distance_zero() {
        let mut rng = Lcg(7);
        for _ in 0..200 {
            let n = 1 + rng.range(40);
            let s = random_tree(&mut rng, n, 3);
            assert_eq!(ted(&s, &s, 0), 0, "{s}");
        }
    }

    #[test]
    fn known_cases() {
        assert_eq!(ted("{a{b}{c}}", "{a{b}{c}}", 5), 0);
        assert_eq!(ted("{a{b}{c}}", "{a{b}{x}}", 5), 1);
        // size difference 3 > k=1 -> k+1
        assert_eq!(ted("{a}", "{a{b}{c}{d}}", 1), 2);
        // true TED 3 but k=2 caps at k+1 = 3
        assert_eq!(ted("{a{b}{c}}", "{x{y}{z}}", 2), 3);
        assert_eq!(ted("{a{b}{c}}", "{x{y}{z}}", 5), 3);
        // delete inner node: children move up
        assert_eq!(ted("{a{b{c}{d}}}", "{a{c}{d}}", 3), 1);
        // k = 0: equal or not
        assert_eq!(ted("{a{b}}", "{a{b}}", 0), 0);
        assert_eq!(ted("{a{b}}", "{a{c}}", 0), 1);
        // chain vs star of same size: 4 nodes each
        assert_eq!(ted("{r{a{b{c}}}}", "{r{a}{b}{c}}", 10), 4);
        // regression: TED == k exactly, upstream TopDiff returned k + 1 here
        assert_eq!(ted("{a{b}{b{b}}}", "{a{a{a}}}", 3), 3);
        assert_eq!(ted("{a{a}}", "{a{b{b}}{a{b}}{b{b}}}", 5), 5);
    }

    #[test]
    fn from_tree_layouts() {
        let mut ld = LabelDict::new();
        let one = idx("{a}", &mut ld);
        assert_eq!(one.tree_size, 1);
        assert_eq!(one.postl_to_size, vec![1]);
        assert_eq!(one.postl_to_depth, vec![0]);
        assert_eq!(one.postl_to_lch, vec![-1]);
        assert_eq!(one.list_kr, vec![0]);
        assert_eq!(one.postl_to_kr_ancestor, vec![0]);

        // {a{b}{c}} -> postorder b=0 c=1 a=2
        let t = idx("{a{b}{c}}", &mut ld);
        assert_eq!(t.postl_to_size, vec![1, 1, 3]);
        assert_eq!(t.postl_to_depth, vec![1, 1, 0]);
        assert_eq!(t.postl_to_lch, vec![-1, -1, 0]);
        assert_eq!(sorted(&t.list_kr), vec![1, 2]);
        assert_eq!(t.postl_to_kr_ancestor, vec![2, 1, 2]);
        let (a, b, c) = (ld["a"].0, ld["b"].0, ld["c"].0);
        assert_eq!(t.postl_to_label_id, vec![b, c, a]);

        // {a{b{d}}{c}} -> postorder d=0 b=1 c=2 a=3
        let t = idx("{a{b{d}}{c}}", &mut ld);
        assert_eq!(t.postl_to_size, vec![1, 2, 1, 4]);
        assert_eq!(t.postl_to_depth, vec![2, 1, 1, 0]);
        assert_eq!(t.postl_to_lch, vec![-1, 0, -1, 1]);
        assert_eq!(sorted(&t.list_kr), vec![2, 3]);
        assert_eq!(t.postl_to_kr_ancestor, vec![3, 3, 2, 3]);
    }

    #[test]
    fn deep_tree_does_not_overflow() {
        // a chain of 10k nodes built directly (no recursion anywhere)
        let n = 10_000;
        let mut arena = ParsedTree::new();
        let mut last = arena.new_node(1);
        for _ in 1..n {
            let c = arena.new_node(1);
            last.append(c, &mut arena);
            last = c;
        }
        let t = TopDiffIndex::from_tree(&arena);
        assert_eq!(t.tree_size, n as i32);
        assert_eq!(t.postl_to_depth[0], n as i32 - 1);
        assert_eq!(t.list_kr, vec![n as i32 - 1]);
    }

    #[test]
    fn e_budget_and_k_relevant() {
        let mut ld = LabelDict::new();
        let t1 = idx("{a{b}{c}}", &mut ld);
        assert_eq!(e_budget(&t1, &t1, 2, 2, 5), 5);
        assert!(k_relevant(&t1, &t1, 2, 2, 5));
        let t2 = idx("{a{b{d}}{c}}", &mut ld);
        assert_eq!(e_budget(&t1, &t2, 0, 3, 0), -2);
        assert!(!k_relevant(&t1, &t2, 0, 3, 0));
    }

    #[test]
    fn band_matrix_translate_and_fill() {
        let inf = f64::INFINITY;
        let mut m = BandMatrix::new(5, 4, inf);
        assert_eq!(m.read_at(2, 3), inf);
        m.set(2, 3, 7.0);
        assert_eq!(m.read_at(2, 3), 7.0);
        assert_eq!(*m.at(2, 3), 7.0);
        let mut z = BandMatrix::new(1, 0, inf);
        z.set(0, 0, 3.5);
        assert_eq!(z.read_at(0, 0), 3.5);
    }
}
