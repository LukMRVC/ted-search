//! The two table distances: exact bounded TED and the cheap metric lower bound
//! `delta = max(SED(pre_a, pre_b), SED(post_a, post_b))` (plain unit-cost string
//! edit distance on the label sequences of the preorder and postorder
//! traversals).
//!
//! Both are (pseudo-)metrics on trees: TED is a metric for unit costs; each SED
//! term is a metric on strings and therefore a pseudo-metric on trees (the
//! traversal map is not injective), and the maximum of two pseudo-metrics is a
//! pseudo-metric. Both are lower bounds of TED (`delta <= TED`: every tree edit
//! operation changes each traversal string by at most one string edit, Guha et
//! al. 2002), so `|delta(Q,p) - delta(T,p)| <= delta(Q,T) <= TED(Q,T)`.

use indextree::NodeEdge;
use ted_verify::{ted_k, TopDiffIndex};
use tree_parsing::{LabelId, ParsedTree};

/// Distance stored in the pivot table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PivotMetric {
    /// Exact unit-cost TED (bounded `ted_k`). Supports reject AND accept.
    Ted,
    /// `max(SED(pre), SED(post))`: metric lower bound of TED. Reject only.
    Sed,
}

/// Per-tree representation needed to evaluate the metric.
#[derive(Debug, Clone)]
pub enum Rep {
    Ted(TopDiffIndex),
    Sed { pre: Vec<LabelId>, post: Vec<LabelId> },
}

/// Preorder and postorder label sequences (iterative; root = first arena node).
pub fn traversals(tree: &ParsedTree) -> (Vec<LabelId>, Vec<LabelId>) {
    let n = tree.count();
    let (mut pre, mut post) = (Vec::with_capacity(n), Vec::with_capacity(n));
    if let Some(root) = tree.iter().next().and_then(|r| tree.get_node_id(r)) {
        for edge in root.traverse(tree) {
            match edge {
                NodeEdge::Start(id) => pre.push(*tree[id].get()),
                NodeEdge::End(id) => post.push(*tree[id].get()),
            }
        }
    }
    (pre, post)
}

impl Rep {
    pub fn new(tree: &ParsedTree, metric: PivotMetric) -> Self {
        match metric {
            PivotMetric::Ted => Rep::Ted(TopDiffIndex::from_tree(tree)),
            PivotMetric::Sed => {
                let (pre, post) = traversals(tree);
                Rep::Sed { pre, post }
            }
        }
    }

    /// Distance to `other` if it is `<= cap`, otherwise exactly `cap + 1`.
    pub fn dist(&self, other: &Rep, cap: u32) -> u32 {
        match (self, other) {
            (Rep::Ted(a), Rep::Ted(b)) => {
                let c = cap.min(i32::MAX as u32 / 4) as i32;
                let d = ted_k(a, b, c);
                if d <= c {
                    d as u32
                } else {
                    cap + 1
                }
            }
            (Rep::Sed { pre: pa, post: qa }, Rep::Sed { pre: pb, post: qb }) => {
                let d1 = sed_capped(pa, pb, cap);
                if d1 > cap {
                    return cap + 1;
                }
                d1.max(sed_capped(qa, qb, cap))
            }
            _ => panic!("pivot metric mismatch"),
        }
    }
}

/// Unit-cost string edit distance if it is `<= cap`, otherwise `cap + 1`
/// (Ukkonen band of half-width `cap`, early exit when a whole band row exceeds
/// `cap`).
pub fn sed_capped(a: &[LabelId], b: &[LabelId], cap: u32) -> u32 {
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let (n, m) = (a.len(), b.len());
    let c = cap as usize;
    if m - n > c {
        return cap + 1;
    }
    let inf = c + 1;
    let mut prev = vec![inf; m + 2];
    let mut cur = vec![inf; m + 2];
    for (j, p) in prev.iter_mut().enumerate().take(m.min(c) + 1) {
        *p = j;
    }
    for i in 1..=n {
        let jlo = i.saturating_sub(c);
        let jhi = m.min(i + c);
        let start = if jlo == 0 {
            cur[0] = i;
            1
        } else {
            cur[jlo - 1] = inf;
            jlo
        };
        let ai = a[i - 1];
        let mut row_min = if jlo == 0 { i } else { inf };
        for j in start..=jhi {
            let sub = prev[j - 1] + (ai != b[j - 1]) as usize;
            let del = prev[j] + 1;
            let ins = cur[j - 1] + 1;
            let v = sub.min(del).min(ins).min(inf);
            cur[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > c {
            return cap + 1;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let d = prev[m];
    if d > c {
        cap + 1
    } else {
        d as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(a: &[i32], b: &[i32]) -> usize {
        let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 0..=a.len() {
            d[i][0] = i;
        }
        for j in 0..=b.len() {
            d[0][j] = j;
        }
        for i in 1..=a.len() {
            for j in 1..=b.len() {
                d[i][j] = (d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize)
                    .min(d[i - 1][j] + 1)
                    .min(d[i][j - 1] + 1);
            }
        }
        d[a.len()][b.len()]
    }

    #[test]
    fn sed_capped_matches_full_dp() {
        let mut s = 12345u64;
        let mut r = move || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as usize
        };
        for _ in 0..3000 {
            let a: Vec<i32> = (0..r() % 12).map(|_| (r() % 3) as i32).collect();
            let b: Vec<i32> = (0..r() % 12).map(|_| (r() % 3) as i32).collect();
            let full = plain(&a, &b);
            for cap in 0..14u32 {
                let want = if full <= cap as usize { full as u32 } else { cap + 1 };
                assert_eq!(sed_capped(&a, &b, cap), want, "{a:?} {b:?} cap {cap}");
            }
        }
    }
}
