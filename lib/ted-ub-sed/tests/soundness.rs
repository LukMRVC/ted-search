//! Soundness of the upper bound, checked independently of the code under
//! test:
//!
//! * every mapping the crate produces is validated with the textbook
//!   definition of an edit mapping (one-to-one, ancestor relation preserved,
//!   left-to-right relation preserved) on preorder intervals computed straight
//!   from the tree, and its cost is recomputed from the labels;
//! * `UB >= exact TED` (`ted_k` with `k = |T1| + |T2|`) on random small trees
//!   with tiny alphabets and on perturbed copies;
//! * an accept (`UB <= k`) never happens for a pair with `TED > k`.

use ted_base::{LowerBoundMethod, TraversalKind, TraversalSelection};
use ted_lb_sed_struct::{StringStructAlgorithm, StringStructEDIndex};
use ted_ub_sed::*;
use ted_verify::{ted_k, TopDiffIndex};
use tree_parsing::{parse_single, LabelDict, ParsedTree};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

/// Plain tree used to generate and perturb test inputs.
#[derive(Clone)]
struct T {
    label: Vec<u8>,
    children: Vec<Vec<usize>>,
    root: usize,
}

impl T {
    fn random(rng: &mut Lcg, n: usize, alphabet: usize) -> T {
        let mut children = vec![vec![]; n];
        for i in 1..n {
            let parent = match rng.next() % 4 {
                0 => i - 1,           // deep
                1 => (i - 1) / 2,     // bushy
                _ => rng.next() % i,  // random
            };
            children[parent].push(i);
        }
        T {
            label: (0..n).map(|_| b'a' + (rng.next() % alphabet) as u8).collect(),
            children,
            root: 0,
        }
    }

    fn nodes(&self) -> Vec<usize> {
        let mut out = vec![];
        let mut stack = vec![self.root];
        while let Some(v) = stack.pop() {
            out.push(v);
            stack.extend(self.children[v].iter().rev());
        }
        out
    }

    fn parent_of(&self, v: usize) -> Option<usize> {
        (0..self.children.len()).find(|&p| self.children[p].contains(&v))
    }

    /// One random edit operation: relabel, delete (non-root) or insert.
    fn edit(&mut self, rng: &mut Lcg, alphabet: usize) {
        let nodes = self.nodes();
        let v = nodes[rng.next() % nodes.len()];
        match rng.next() % 3 {
            0 => self.label[v] = b'a' + (rng.next() % alphabet) as u8,
            1 => {
                if let Some(p) = self.parent_of(v) {
                    let pos = self.children[p].iter().position(|&c| c == v).unwrap();
                    let kids = std::mem::take(&mut self.children[v]);
                    self.children[p].splice(pos..=pos, kids);
                }
            }
            _ => {
                // new node under v adopting a consecutive run of v's children
                let new = self.label.len();
                self.label.push(b'a' + (rng.next() % alphabet) as u8);
                let c = self.children[v].len();
                let from = rng.next() % (c + 1);
                let to = from + rng.next() % (c - from + 1);
                let adopted: Vec<usize> = self.children[v].splice(from..to, [new]).collect();
                self.children.push(adopted);
            }
        }
    }

    fn bracket(&self) -> String {
        fn emit(t: &T, v: usize, out: &mut String) {
            out.push('{');
            out.push(t.label[v] as char);
            for &c in &t.children[v] {
                emit(t, c, out);
            }
            out.push('}');
        }
        let mut s = String::new();
        emit(self, self.root, &mut s);
        s
    }
}

/// Preorder facts read directly from the parsed tree (independent of the
/// structural coordinates the crate under test works with).
struct Facts {
    label: Vec<i32>,     // by preorder rank
    desc: Vec<usize>,    // number of descendants, by preorder rank
    post: Vec<u32>,      // postorder rank, by preorder rank
}

fn facts(tree: &ParsedTree) -> Facts {
    fn go(nid: indextree::NodeId, tree: &ParsedTree, f: &mut Facts, next_post: &mut u32) -> usize {
        let pre = f.label.len();
        f.label.push(*tree.get(nid).unwrap().get());
        f.desc.push(0);
        f.post.push(0);
        let mut size = 1;
        for c in nid.children(tree) {
            size += go(c, tree, f, next_post);
        }
        f.desc[pre] = size - 1;
        f.post[pre] = *next_post;
        *next_post += 1;
        size
    }
    let root = tree.get_node_id(tree.iter().next().unwrap()).unwrap();
    let mut f = Facts { label: vec![], desc: vec![], post: vec![] };
    go(root, tree, &mut f, &mut 0);
    f
}

/// Textbook validity check + cost of a mapping given as preorder-rank pairs.
fn check_mapping(a: &Facts, b: &Facts, m: &[(u32, u32)]) -> usize {
    let anc = |f: &Facts, x: usize, y: usize| x < y && y <= x + f.desc[x];
    let left = |f: &Facts, x: usize, y: usize| x + f.desc[x] < y;
    let mut relabels = 0;
    for (n, &(v, w)) in m.iter().enumerate() {
        let (v, w) = (v as usize, w as usize);
        assert!(v < a.label.len() && w < b.label.len(), "node out of range");
        relabels += usize::from(a.label[v] != b.label[w]);
        for &(v2, w2) in &m[n + 1..] {
            let (v2, w2) = (v2 as usize, w2 as usize);
            assert!(v != v2 && w != w2, "not one-to-one: {m:?}");
            assert_eq!(anc(a, v, v2), anc(b, w, w2), "ancestor not preserved: {m:?}");
            assert_eq!(anc(a, v2, v), anc(b, w2, w), "ancestor not preserved: {m:?}");
            assert_eq!(left(a, v, v2), left(b, w, w2), "sibling order not preserved: {m:?}");
            assert_eq!(left(a, v2, v), left(b, w2, w), "sibling order not preserved: {m:?}");
        }
    }
    a.label.len() + b.label.len() - 2 * m.len() + relabels
}

const KINDS: [TraversalKind; 4] = [
    TraversalKind::Preorder,
    TraversalKind::Postorder,
    TraversalKind::ReversedPreorder,
    TraversalKind::ReversedPostorder,
];

fn index(tree: &ParsedTree, first: TraversalKind, second: TraversalKind) -> StringStructEDIndex {
    StringStructAlgorithm::new(first, second)
        .preprocess(std::slice::from_ref(tree))
        .unwrap()
        .remove(0)
}

fn exact_ted(a: &ParsedTree, b: &ParsedTree) -> usize {
    let k = (a.count() + b.count()) as i32;
    let d = ted_k(&TopDiffIndex::from_tree(a), &TopDiffIndex::from_tree(b), k);
    assert!(d <= k);
    d as usize
}

/// Random pairs: unrelated small trees and perturbed copies.
fn pairs(seed: u64, count: usize, max_n: usize) -> Vec<(ParsedTree, ParsedTree)> {
    let mut rng = Lcg(seed);
    let mut ld = LabelDict::new();
    (0..count)
        .map(|i| {
            let alphabet = 1 + rng.next() % 3;
            let na = 1 + rng.next() % max_n;
            let a = T::random(&mut rng, na, alphabet);
            let b = if i % 2 == 0 {
                let mut b = a.clone();
                for _ in 0..1 + rng.next() % 5 {
                    b.edit(&mut rng, alphabet);
                }
                b
            } else {
                let nb = 1 + rng.next() % max_n;
                T::random(&mut rng, nb, alphabet)
            };
            (parse_single(a.bracket(), &mut ld), parse_single(b.bracket(), &mut ld))
        })
        .collect()
}

#[test]
fn other_ranks_match_the_tree() {
    let mut rng = Lcg(5);
    let mut ld = LabelDict::new();
    let mut out = Vec::new();
    for _ in 0..3000 {
        let n = 1 + rng.next() % 40;
        let t = T::random(&mut rng, n, 2);
        let tree = parse_single(t.bracket(), &mut ld);
        let f = facts(&tree);
        let n = f.label.len();
        let mut pre_of_post = vec![0u32; n];
        for (pre, &post) in f.post.iter().enumerate() {
            pre_of_post[post as usize] = pre as u32;
        }
        for kind in KINDS {
            let idx = index(&tree, kind, kind);
            other_ranks(kind, &idx.first_traversal, &mut out);
            let want: Vec<u32> = (0..n)
                .map(|i| match kind {
                    TraversalKind::Preorder => f.post[i],
                    TraversalKind::ReversedPostorder => f.post[n - 1 - i],
                    TraversalKind::Postorder => pre_of_post[i],
                    TraversalKind::ReversedPreorder => pre_of_post[n - 1 - i],
                })
                .collect();
            assert_eq!(out, want, "{kind:?} {}", t.bracket());
            assert_eq!(is_preorder_type(kind), matches!(kind, TraversalKind::Preorder | TraversalKind::ReversedPostorder));
        }
    }
}

#[test]
fn every_mapping_is_valid_and_ub_is_at_least_ted() {
    let mut scratch = UbScratch::default();
    let (mut oq, mut ot) = (Vec::new(), Vec::new());
    let (mut produced, mut tight, mut partial, mut augmented) = (0usize, 0usize, 0usize, 0usize);
    for (a, b) in pairs(11, 4000, 13) {
        let ted = exact_ted(&a, &b);
        let (fa, fb) = (facts(&a), facts(&b));
        for kind in KINDS {
            let (ia, ib) = (index(&a, kind, kind), index(&b, kind, kind));
            other_ranks(kind, &ia.first_traversal, &mut oq);
            other_ranks(kind, &ib.first_traversal, &mut ot);
            for tol in [0usize, 1, 2, 4, 8, 26] {
                let (sa, sb) = (&ia.first_traversal, &ib.first_traversal);
                let plain = MappingOpts { want_mapping: true, augment_above: None };
                let Some(u) = traversal_upper_bound(sa, sb, &oq, &ot, tol, &mut scratch, plain) else {
                    continue;
                };
                let m = mapping_in_preorder(kind, &oq, &ot, &scratch);
                assert_eq!(m.len(), u.kept);
                let cost = check_mapping(&fa, &fb, &m);
                assert_eq!(cost, u.ub, "reported cost differs from the mapping's cost");
                assert!(u.ub >= ted, "UB {} < TED {ted}", u.ub);
                // the weight-only path must agree with the reconstructing one
                let again =
                    traversal_upper_bound(sa, sb, &oq, &ot, tol, &mut scratch, MappingOpts::default()).unwrap();
                assert_eq!(again.ub, u.ub);
                // greedy augmentation: still a valid mapping, never worse
                let aug = MappingOpts { want_mapping: true, augment_above: Some(0) };
                let v = traversal_upper_bound(sa, sb, &oq, &ot, tol, &mut scratch, aug).unwrap();
                let m = mapping_in_preorder(kind, &oq, &ot, &scratch);
                let cost = check_mapping(&fa, &fb, &m);
                assert_eq!(cost, v.ub, "augmented: reported cost differs from the mapping's cost");
                assert!(v.ub >= ted && v.ub <= u.ub, "augmented UB {} vs {} / TED {ted}", v.ub, u.ub);
                produced += 1;
                tight += usize::from(u.ub == ted);
                partial += usize::from(u.kept < u.aligned);
                augmented += usize::from(v.ub < u.ub);
            }
        }
    }
    // the test is not vacuous: many mappings, many tight, many needing the LIS
    assert!(produced > 20_000, "{produced}");
    assert!(tight * 4 > produced, "{tight}/{produced}");
    assert!(partial > 1000, "{partial}");
    assert!(augmented > 1000, "{augmented}");
}

#[test]
fn accept_never_fires_above_the_threshold() {
    let strategies = [
        UbStrategy { second_traversal: false, tighten: false, max_rungs: 1, augment: false },
        UbStrategy { second_traversal: true, tighten: false, max_rungs: 1, augment: true },
        UbStrategy { second_traversal: true, tighten: true, max_rungs: 2, augment: false },
        UbStrategy::default(),
        UbStrategy { second_traversal: true, tighten: true, max_rungs: 64, augment: true },
    ];
    let selections = [
        (TraversalKind::ReversedPreorder, TraversalKind::Preorder),
        (TraversalKind::Preorder, TraversalKind::Postorder),
        (TraversalKind::ReversedPostorder, TraversalKind::Postorder),
    ];
    let mut scratch = UbScratch::default();
    let (mut ra, mut rb) = (TreeRanks::default(), TreeRanks::default());
    let (mut accepts, mut results, mut lb_raised) = (0usize, 0usize, 0usize);
    for (n, (a, b)) in pairs(77, 6000, 14).into_iter().enumerate() {
        let ted = exact_ted(&a, &b);
        let (first, second) = selections[n % selections.len()];
        let sel = TraversalSelection { first, second };
        let algo = StringStructAlgorithm::new(first, second);
        let (ia, ib) = (index(&a, first, second), index(&b, first, second));
        ra.compute(sel, &ia);
        rb.compute(sel, &ib);
        for k in [0usize, 1, 2, 3, 5, 8, 13, 30] {
            let lb = algo.lower_bound(&ia, &ib, k);
            if lb > k {
                assert!(ted > k, "the lower bound itself rejected a result");
                continue;
            }
            results += usize::from(ted <= k);
            for (s, st) in strategies.iter().enumerate() {
                for hint in [0, lb] {
                    let r = upper_bound(&ia, &mut ra, &ib, &mut rb, sel, k, hint, *st, &mut scratch);
                    assert!(r.ub >= ted, "UB {} < TED {ted}", r.ub);
                    if r.ub <= k {
                        assert!(ted <= k, "accepted a pair with TED {ted} > k {k}");
                        accepts += usize::from(s == 3 && hint == lb);
                    }
                    // the lower bound learned on the tolerance ladder is valid
                    // whenever the pair is a result at this threshold
                    if ted <= k {
                        assert!(r.lb <= ted, "ladder LB {} > TED {ted} (k {k})", r.lb);
                        lb_raised += usize::from(r.lb > lb);
                    }
                }
            }
        }
    }
    assert!(results > 5000, "{results}");
    assert!(accepts * 2 > results, "accept rate too low to be a test: {accepts}/{results}");
    let _ = lb_raised;
}
