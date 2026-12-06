//! Upper bound of the unit-cost tree edit distance derived from the
//! `sed-struct` string alignment, used to ACCEPT search results without
//! running exact TED. See `docs/ub-accept.md` for the full argument.
//!
//! 1. Align the traversal strings of the two trees with the frontier DP of the
//!    `sed-struct` lower bound ([`ted_lb_sed_struct::align`]). The aligned
//!    pairs `P` are strictly increasing in the traversal order (preorder for a
//!    preorder-type traversal, postorder for a postorder-type one).
//! 2. A set of node pairs is an edit mapping of ordered trees iff it is
//!    strictly increasing in BOTH preorder and postorder rank. Every subset of
//!    `P` is increasing in the first order already, so the best mapping inside
//!    `P` is the heaviest chain in the other order: a weighted longest
//!    increasing subsequence (weight 2 for equal labels, 1 for a relabel).
//! 3. Optionally the mapping is extended greedily with further pairs that
//!    keep it a chain in both orders.
//! 4. `cost = |Q| + |T| - weight` is the cost of a real edit mapping, hence
//!    `TED <= cost`. If `cost <= k` the pair is a result.
//!
//! The complementary rank of every string position is recomputed from the
//! traversal string itself ([`other_ranks`], linear), so the filter needs no
//! stored data besides what the lower bound already has.

use ted_base::{TraversalKind, TraversalSelection};
use ted_lb_sed_struct::align::{align, FrontierScratch};
use ted_lb_sed_struct::{StringStructEDIndex, TraversalCharacter};

/// `true` if string position order equals (reversed) PREORDER, `false` if it
/// equals (reversed) POSTORDER.
///
/// The four `sed-struct` traversals are: `Preorder` = preorder;
/// `ReversedPostorder` = preorder read backwards; `Postorder` = postorder;
/// `ReversedPreorder` = postorder read backwards.
pub fn is_preorder_type(kind: TraversalKind) -> bool {
    matches!(kind, TraversalKind::Preorder | TraversalKind::ReversedPostorder)
}

/// For every position of the traversal string `s` of the given kind, the rank
/// of that node in the COMPLEMENTARY order: the postorder rank for the
/// preorder-type traversals, the preorder rank for the postorder-type ones.
///
/// Uses only the structural coordinates stored in the string (O(n), a stack).
pub fn other_ranks(kind: TraversalKind, s: &[TraversalCharacter], out: &mut Vec<u32>) {
    let n = s.len();
    out.clear();
    out.reserve(n);
    match kind {
        // Top-down strings: the node at position i is followed by its `desc`
        // descendants. Depth = number of enclosing subtrees still open.
        TraversalKind::Preorder | TraversalKind::ReversedPreorder => {
            let pre_kind = kind == TraversalKind::Preorder;
            let mut open_until: Vec<usize> = Vec::new();
            for (i, c) in s.iter().enumerate() {
                // preorder: sum = foll + desc, diff = desc - foll
                // reversed postorder string: sum = prec + desc, diff = prec - desc
                let desc = if pre_kind { (c.sum + c.diff) / 2 } else { (c.sum - c.diff) / 2 } as usize;
                while open_until.last().is_some_and(|&e| e < i) {
                    open_until.pop();
                }
                let depth = open_until.len();
                if desc > 0 {
                    open_until.push(i + desc);
                }
                let rank = if pre_kind {
                    // post = pre + desc - depth
                    i + desc - depth
                } else {
                    // pre = post - desc + depth, post = n - 1 - i
                    n - 1 - i - desc + depth
                };
                out.push(rank as u32);
            }
        }
        // Bottom-up strings: the depth is stored; the descendants are the
        // already finished deeper subtrees on top of the stack.
        TraversalKind::Postorder | TraversalKind::ReversedPostorder => {
            let post_kind = kind == TraversalKind::Postorder;
            let mut done: Vec<(usize, usize)> = Vec::new(); // (depth, subtree size)
            for (i, c) in s.iter().enumerate() {
                // postorder: sum = foll + anc, diff = foll - anc
                // reversed preorder string: sum = prec + anc, diff = anc - prec
                let depth = if post_kind { (c.sum - c.diff) / 2 } else { (c.sum + c.diff) / 2 } as usize;
                let mut desc = 0;
                while done.last().is_some_and(|&(d, _)| d > depth) {
                    desc += done.pop().unwrap().1;
                }
                done.push((depth, desc + 1));
                let rank = if post_kind {
                    // pre = post - desc + depth
                    i - desc + depth
                } else {
                    // post = pre + desc - depth, pre = n - 1 - i
                    n - 1 - i + desc - depth
                };
                out.push(rank as u32);
            }
        }
    }
}

/// Complementary ranks of both traversal strings of one tree. The second one
/// is only computed when an alignment of the second traversal is requested.
#[derive(Debug, Default, Clone)]
pub struct TreeRanks {
    pub first: Vec<u32>,
    pub second: Vec<u32>,
    second_valid: bool,
}

impl TreeRanks {
    /// Ranks of the first traversal now, of the second one on demand
    /// ([`ensure_second`](Self::ensure_second)).
    pub fn compute(&mut self, sel: TraversalSelection, idx: &StringStructEDIndex) {
        other_ranks(sel.first, &idx.first_traversal, &mut self.first);
        self.second_valid = false;
    }

    pub fn ensure_second(&mut self, sel: TraversalSelection, idx: &StringStructEDIndex) {
        if !self.second_valid {
            other_ranks(sel.second, &idx.second_traversal, &mut self.second);
            self.second_valid = true;
        }
    }
}

/// Heaviest subset of `pairs` (string positions `(i, j)`, strictly increasing
/// in both components) that is also strictly increasing in
/// `(oq[i], ot[j])`; weight 2 if the labels are equal, else 1.
#[derive(Debug, Default, Clone)]
pub struct ChainScratch {
    /// pair index + 1 by `oq` rank; all zero between calls
    slot: Vec<u32>,
    /// pair indices ordered by `oq`
    order: Vec<u32>,
    /// Fenwick tree over `ot` ranks: prefix maximum of (chain weight, pair + 1)
    fen: Vec<(u32, u32)>,
    /// per pair (in `order`): predecessor pair + 1 on its best chain
    parent: Vec<u32>,
    /// result of the last call: indices into `pairs` of the kept pairs, ascending
    pub kept: Vec<u32>,
}

impl ChainScratch {
    /// Returns the weight of the best chain. With `want_kept` the chosen pair
    /// indices are left in `self.kept`.
    #[allow(clippy::too_many_arguments)]
    pub fn best_chain(
        &mut self,
        pairs: &[(u32, u32)],
        sq: &[TraversalCharacter],
        st: &[TraversalCharacter],
        oq: &[u32],
        ot: &[u32],
        want_kept: bool,
    ) -> usize {
        self.kept.clear();
        if self.slot.len() < oq.len() {
            self.slot.resize(oq.len(), 0);
        }
        // Counting sort by oq (a permutation, so a scatter is enough). While
        // scattering, enforce what the caller promised: strictly increasing
        // string positions (a pair violating it is dropped - a subset of an
        // alignment is still an alignment).
        let mut last: Option<(u32, u32)> = None;
        for (p, &(i, j)) in pairs.iter().enumerate() {
            let fine = (i as usize) < oq.len()
                && (j as usize) < ot.len()
                && last.is_none_or(|(li, lj)| li < i && lj < j);
            if fine {
                last = Some((i, j));
                self.slot[oq[i as usize] as usize] = p as u32 + 1;
            }
        }
        self.order.clear();
        let mut increasing = true;
        let mut prev_key: i64 = -1;
        let mut total = 0usize;
        for s in self.slot[..oq.len()].iter_mut() {
            if *s != 0 {
                let p = *s - 1;
                *s = 0;
                let (i, j) = pairs[p as usize];
                let key = ot[j as usize] as i64;
                increasing &= key > prev_key;
                prev_key = key;
                total += 1 + usize::from(sq[i as usize].char == st[j as usize].char);
                self.order.push(p);
            }
        }
        if increasing {
            // the whole alignment is a tree mapping
            if want_kept {
                self.kept.extend_from_slice(&self.order);
                self.kept.sort_unstable();
            }
            return total;
        }

        // weighted LIS over ot with a Fenwick prefix maximum
        let n = ot.len();
        if self.fen.len() < n + 1 {
            self.fen.resize(n + 1, (0, 0));
        }
        self.parent.clear();
        let mut best = (0u32, 0u32); // (weight, position in order + 1)
        for (pos, &p) in self.order.iter().enumerate() {
            let (i, j) = pairs[p as usize];
            let key = ot[j as usize] as usize; // 0-based rank
            let w = 1 + u32::from(sq[i as usize].char == st[j as usize].char);
            // best chain ending at a rank < key: prefix [1..=key] in 1-based
            let mut acc = (0u32, 0u32);
            let mut x = key;
            while x > 0 {
                if self.fen[x].0 > acc.0 {
                    acc = self.fen[x];
                }
                x &= x - 1;
            }
            let mine = (acc.0 + w, pos as u32 + 1);
            self.parent.push(acc.1);
            let mut x = key + 1;
            while x <= n {
                if self.fen[x].0 < mine.0 {
                    self.fen[x] = mine;
                }
                x += x & x.wrapping_neg();
            }
            if mine.0 > best.0 {
                best = mine;
            }
        }
        // reset the touched Fenwick cells
        for &p in &self.order {
            let mut x = ot[pairs[p as usize].1 as usize] as usize + 1;
            while x <= n {
                self.fen[x] = (0, 0);
                x += x & x.wrapping_neg();
            }
        }
        if want_kept {
            let mut pos = best.1;
            while pos != 0 {
                self.kept.push(self.order[pos as usize - 1]);
                pos = self.parent[pos as usize - 1];
            }
            self.kept.sort_unstable();
        }
        best.0 as usize
    }
}

/// Buffers for [`traversal_upper_bound`] / [`upper_bound`].
#[derive(Debug, Default, Clone)]
pub struct UbScratch {
    frontier: FrontierScratch,
    /// aligned string positions of the last alignment
    pub pairs: Vec<(u32, u32)>,
    pub chain: ChainScratch,
    /// The mapping of the last call that asked for it: string positions
    /// `(i, j)`, ascending.
    pub mapping: Vec<(u32, u32)>,
    aug: AugmentScratch,
}

#[derive(Debug, Default, Clone)]
struct AugmentScratch {
    /// image + 1 of every Q / T string position (0 = unmapped)
    mq: Vec<u32>,
    mt: Vec<u32>,
    /// Q string position by complementary rank
    inv_q: Vec<u32>,
    /// first allowed T position after the nearest mapped Q position to the right
    hi_j: Vec<u32>,
}

/// Greedy augmentation of a valid mapping (string positions, ascending):
/// adds unmapped pairs that keep it a chain in both orders, first pairs with
/// equal labels (weight 2), then relabel pairs (weight 1). Returns the weight
/// gained; `mapping` is rebuilt to include the new pairs.
///
/// A pair `(i, j)` may be added iff `j` lies strictly between the images of
/// the nearest mapped neighbours of `i` in string order AND `ot[j]` lies
/// strictly between the complementary ranks of the images of the nearest
/// mapped neighbours of `i` in the complementary order: the mapping is a
/// chain in both orders, so agreeing with the immediate neighbours means
/// agreeing with every pair. The work is capped (linear in the tree sizes).
fn augment(
    sq: &[TraversalCharacter],
    st: &[TraversalCharacter],
    oq: &[u32],
    ot: &[u32],
    mapping: &mut Vec<(u32, u32)>,
    a: &mut AugmentScratch,
) -> usize {
    let (nq, nt) = (sq.len(), st.len());
    if mapping.len() == nq.min(nt) {
        return 0;
    }
    a.mq.clear();
    a.mq.resize(nq, 0);
    a.mt.clear();
    a.mt.resize(nt, 0);
    a.inv_q.clear();
    a.inv_q.resize(nq, 0);
    a.hi_j.clear();
    a.hi_j.resize(nq, 0);
    for (i, &r) in oq.iter().enumerate() {
        a.inv_q[r as usize] = i as u32;
    }
    for &(i, j) in mapping.iter() {
        a.mq[i as usize] = j + 1;
        a.mt[j as usize] = i + 1;
    }
    let mut budget = 64 * (nq + nt) + 1024;
    let mut gain = 0;
    'passes: for pass in 0..2 {
        // exclusive upper end of the T window in string order
        let mut hi = nt as u32;
        for i in (0..nq).rev() {
            a.hi_j[i] = hi;
            if a.mq[i] != 0 {
                hi = a.mq[i] - 1;
            }
        }
        let mut lo_j = 0u32; // first allowed T position
        for i in 0..nq {
            if a.mq[i] != 0 {
                lo_j = a.mq[i];
                continue;
            }
            let hi_j = a.hi_j[i];
            if lo_j >= hi_j {
                continue;
            }
            // window in the complementary order
            let r = oq[i] as usize;
            let mut lo_o = 0u32;
            let mut x = r;
            while x > 0 {
                x -= 1;
                let img = a.mq[a.inv_q[x] as usize];
                if img != 0 {
                    lo_o = ot[img as usize - 1] + 1;
                    break;
                }
            }
            let mut hi_o = nt as u32;
            let mut y = r + 1;
            while y < nq {
                let img = a.mq[a.inv_q[y] as usize];
                if img != 0 {
                    hi_o = ot[img as usize - 1];
                    break;
                }
                y += 1;
            }
            let work = (r - x) + (y - r) + (hi_j - lo_j) as usize;
            if work > budget {
                break 'passes;
            }
            budget -= work;
            if lo_o >= hi_o {
                continue;
            }
            for j in lo_j..hi_j {
                let ju = j as usize;
                if a.mt[ju] == 0
                    && (lo_o..hi_o).contains(&ot[ju])
                    && (pass == 1 || sq[i].char == st[ju].char)
                {
                    a.mq[i] = j + 1;
                    a.mt[ju] = i as u32 + 1;
                    gain += 1 + usize::from(sq[i].char == st[ju].char);
                    lo_j = j + 1;
                    break;
                }
            }
        }
    }
    if gain > 0 {
        mapping.clear();
        mapping.extend(
            a.mq.iter()
                .enumerate()
                .filter(|(_, &img)| img != 0)
                .map(|(i, &img)| (i as u32, img - 1)),
        );
    }
    gain
}

/// Outcome of one alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraversalUb {
    /// `sed-struct` distance of the two strings at the tolerance used (a lower
    /// bound of TED if TED <= tolerance).
    pub dist: usize,
    /// Cost of the edit mapping found: `TED <= ub`.
    pub ub: usize,
    /// Number of aligned pairs.
    pub aligned: usize,
    /// Size of the mapping left in `scratch.mapping` (only meaningful when a
    /// mapping was requested or the augmentation ran).
    pub kept: usize,
}

/// What [`traversal_upper_bound`] should do beyond the plain bound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MappingOpts {
    /// Leave the mapping in `scratch.mapping`.
    pub want_mapping: bool,
    /// Greedily extend the mapping with further consistent pairs when its
    /// cost is still above this value (`Some(k)` for an accept test at `k`,
    /// `Some(0)` for "always").
    pub augment_above: Option<usize>,
}

/// One alignment of the strings `sq`, `st` (same traversal kind, `oq`/`ot` =
/// their [`other_ranks`]) at structural tolerance `tol`, turned into an edit
/// mapping. `None` if the strings are further apart than `tol`.
pub fn traversal_upper_bound(
    sq: &[TraversalCharacter],
    st: &[TraversalCharacter],
    oq: &[u32],
    ot: &[u32],
    tol: usize,
    scratch: &mut UbScratch,
    opts: MappingOpts,
) -> Option<TraversalUb> {
    debug_assert!(sq.len() == oq.len() && st.len() == ot.len());
    let dist = align(sq, st, tol, &mut scratch.frontier, &mut scratch.pairs);
    if dist == usize::MAX {
        return None;
    }
    let mut weight = scratch.chain.best_chain(&scratch.pairs, sq, st, oq, ot, false);
    let total = sq.len() + st.len();
    let augment = opts.augment_above.is_some_and(|limit| total - weight > limit);
    if opts.want_mapping || augment {
        let w2 = scratch.chain.best_chain(&scratch.pairs, sq, st, oq, ot, true);
        debug_assert_eq!(w2, weight);
        scratch.mapping.clear();
        let pairs = &scratch.pairs;
        scratch.mapping.extend(scratch.chain.kept.iter().map(|&x| pairs[x as usize]));
        if augment {
            weight += augment_mapping(sq, st, oq, ot, scratch);
        }
    }
    Some(TraversalUb {
        dist,
        ub: total - weight,
        aligned: scratch.pairs.len(),
        kept: scratch.mapping.len(),
    })
}

fn augment_mapping(
    sq: &[TraversalCharacter],
    st: &[TraversalCharacter],
    oq: &[u32],
    ot: &[u32],
    scratch: &mut UbScratch,
) -> usize {
    augment(sq, st, oq, ot, &mut scratch.mapping, &mut scratch.aug)
}

/// The mapping of the last [`traversal_upper_bound`] call that asked for it,
/// as `(preorder rank in Q, preorder rank in T)` pairs.
pub fn mapping_in_preorder(
    kind: TraversalKind,
    oq: &[u32],
    ot: &[u32],
    scratch: &UbScratch,
) -> Vec<(u32, u32)> {
    let (nq, nt) = (oq.len() as u32, ot.len() as u32);
    scratch
        .mapping
        .iter()
        .map(|&(i, j)| {
            match kind {
                TraversalKind::Preorder => (i, j),
                TraversalKind::ReversedPostorder => (nq - 1 - i, nt - 1 - j),
                TraversalKind::Postorder | TraversalKind::ReversedPreorder => {
                    (oq[i as usize], ot[j as usize])
                }
            }
        })
        .collect()
}

/// How [`upper_bound`] searches for a mapping of cost `<= k`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UbStrategy {
    /// Also align the second traversal when the first one is not enough.
    pub second_traversal: bool,
    /// Try tightened structural tolerances first (see [`upper_bound`]).
    pub tighten: bool,
    /// Maximal number of tolerances tried (>= 1; the last one is always `k`).
    pub max_rungs: u32,
    /// Greedily extend a mapping that is not yet good enough (see
    /// [`MappingOpts::augment_above`]).
    pub augment: bool,
}

impl Default for UbStrategy {
    fn default() -> Self {
        Self {
            second_traversal: true,
            tighten: true,
            max_rungs: 2,
            augment: true,
        }
    }
}

/// Result of [`upper_bound`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UbResult {
    /// Best (smallest) mapping cost found; `usize::MAX` if no alignment within
    /// the tolerance exists. `TED <= ub`.
    pub ub: usize,
    /// A lower bound of TED learned on the way (`>= lb_hint`): a tolerance
    /// `t` at which a string distance exceeds `t` proves `TED > t`.
    pub lb: usize,
    /// Number of alignments computed.
    pub alignments: u32,
}

/// Searches for an edit mapping of cost `<= k` between the trees behind `q`
/// and `t` (their two `sed-struct` traversal strings of kinds `sel`; `rq`, `rt`
/// = [`TreeRanks::compute`] of each). Stops at the first mapping of cost `<= k`.
///
/// `lb_hint` must be a valid lower bound of TED (0 is always fine; the value
/// returned by the `sed-struct` lower bound at threshold `k` is the natural
/// choice).
///
/// Tolerance ladder (`strategy.tighten`): the lower-bound DP only allows a
/// pair of positions whose structural coordinates differ by at most the
/// remaining budget `tol - edits`. Any tolerance gives a valid alignment, but
/// a small one admits fewer structurally implausible pairs, so its alignment
/// is far more often a tree mapping. If `TED = d` then the strings are within
/// distance `d` at tolerance `d` (that is the lower-bound property), so the
/// ladder starts at `tol = lb_hint` and widens (`lb`, `2 lb + 1`, ..., `k`).
/// A tolerance at which the strings are too far apart raises the lower bound.
#[allow(clippy::too_many_arguments)]
pub fn upper_bound(
    q: &StringStructEDIndex,
    rq: &mut TreeRanks,
    t: &StringStructEDIndex,
    rt: &mut TreeRanks,
    sel: TraversalSelection,
    k: usize,
    lb_hint: usize,
    strategy: UbStrategy,
    scratch: &mut UbScratch,
) -> UbResult {
    let mut res = UbResult {
        ub: usize::MAX,
        lb: lb_hint,
        alignments: 0,
    };
    if q.tree_size.abs_diff(t.tree_size) > k || lb_hint > k {
        return res;
    }
    let mut tol = if strategy.tighten { lb_hint.min(k) } else { k };
    let mut rungs_left = strategy.max_rungs.max(1);
    loop {
        rungs_left -= 1;
        if rungs_left == 0 {
            tol = k;
        }
        let mut feasible = true;
        for second in [false, true] {
            if second && !strategy.second_traversal {
                break;
            }
            let (sq, st, oq, ot) = if second {
                rq.ensure_second(sel, q);
                rt.ensure_second(sel, t);
                (&q.second_traversal, &t.second_traversal, &rq.second, &rt.second)
            } else {
                (&q.first_traversal, &t.first_traversal, &rq.first, &rt.first)
            };
            res.alignments += 1;
            let opts = MappingOpts {
                want_mapping: false,
                augment_above: strategy.augment.then_some(k),
            };
            match traversal_upper_bound(sq, st, oq, ot, tol, scratch, opts) {
                Some(u) if u.dist <= tol => {
                    res.ub = res.ub.min(u.ub);
                    if res.ub <= k {
                        return res;
                    }
                }
                // distance > tol at tolerance tol: TED > tol
                _ => {
                    feasible = false;
                    break;
                }
            }
        }
        if !feasible {
            res.lb = res.lb.max(tol + 1);
        }
        if tol >= k {
            return res;
        }
        tol = (2 * tol + 1).max(res.lb).min(k);
    }
}
