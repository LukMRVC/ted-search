//! Soundness tests of the posting-list candidate source.
//!
//! (a) trees obtained from the query by <= k random edit operations must be
//!     candidates at threshold k (tiny alphabets, k from 0 beyond tree size);
//! (b) on random collections the candidate set contains every tree with
//!     ted_k <= k, and the engine result with the source equals the one without;
//! (c) region vectors equal a naive computation.

use ted_idx_postings::{node_vectors, PostingsSource, ProbeMode};
use ted_search::{parse_single, ted_k, LabelDict, ParsedTree, SearchEngine, TopDiffIndex};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
    fn below(&mut self, n: usize) -> usize {
        self.next() % n
    }
}

#[derive(Clone, Debug)]
struct N {
    l: u8,
    c: Vec<N>,
}

impl N {
    fn size(&self) -> usize {
        1 + self.c.iter().map(N::size).sum::<usize>()
    }
    fn bracket(&self, out: &mut String) {
        out.push('{');
        out.push((b'a' + self.l) as char);
        for c in &self.c {
            c.bracket(out);
        }
        out.push('}');
    }
    fn parse(&self, ld: &mut LabelDict) -> ParsedTree {
        let mut s = String::new();
        self.bracket(&mut s);
        parse_single(s, ld)
    }
}

fn nth_mut<'a>(n: &'a mut N, idx: &mut usize) -> Option<&'a mut N> {
    if *idx == 0 {
        return Some(n);
    }
    *idx -= 1;
    for c in &mut n.c {
        if let Some(x) = nth_mut(c, idx) {
            return Some(x);
        }
    }
    None
}

fn random_tree(rng: &mut Lcg, n: usize, alpha: usize) -> N {
    let mut parent = vec![0usize; n];
    for i in 1..n {
        parent[i] = if rng.below(3) == 0 { i - 1 } else { rng.below(i) };
    }
    // build recursively via child lists
    let mut ch = vec![vec![]; n];
    for i in 1..n {
        ch[parent[i]].push(i);
    }
    let lab: Vec<u8> = (0..n).map(|_| rng.below(alpha) as u8).collect();
    fn build(i: usize, ch: &[Vec<usize>], lab: &[u8]) -> N {
        N { l: lab[i], c: ch[i].iter().map(|&c| build(c, ch, lab)).collect() }
    }
    build(0, &ch, &lab)
}

/// One random unit-cost tree edit operation (relabel / insert / delete).
fn edit(rng: &mut Lcg, t: &mut N, alpha: usize) {
    loop {
        match rng.below(3) {
            0 => {
                let mut i = rng.below(t.size());
                nth_mut(t, &mut i).unwrap().l = rng.below(alpha) as u8;
                return;
            }
            1 => {
                // insert a node under x, adopting a contiguous run of x's children
                let mut i = rng.below(t.size());
                let x = nth_mut(t, &mut i).unwrap();
                let a = rng.below(x.c.len() + 1);
                let b = a + rng.below(x.c.len() - a + 1);
                let adopted: Vec<N> = x.c.drain(a..b).collect();
                x.c.insert(a, N { l: rng.below(alpha) as u8, c: adopted });
                return;
            }
            _ => {
                // delete a non-root node (children are spliced into the parent) or a single-child root
                if t.c.len() == 1 && rng.below(t.size()) == 0 {
                    let only = t.c.pop().unwrap();
                    *t = only;
                    return;
                }
                if t.size() == 1 {
                    continue;
                }
                let mut i = rng.below(t.size());
                let x = nth_mut(t, &mut i).unwrap();
                if x.c.is_empty() {
                    continue;
                }
                let ci = rng.below(x.c.len());
                let del = x.c.remove(ci);
                for (o, g) in del.c.into_iter().enumerate() {
                    x.c.insert(ci + o, g);
                }
                return;
            }
        }
    }
}

fn modes() -> [ProbeMode; 3] {
    [ProbeMode::KPlus1, ProbeMode::TwoK, ProbeMode::All]
}

fn window(sizes: &[usize], q: usize, k: usize) -> std::ops::Range<usize> {
    let lo = sizes.partition_point(|&s| s < q.saturating_sub(k));
    let hi = sizes.partition_point(|&s| s <= q + k);
    lo..hi.max(lo)
}

#[test]
fn edited_trees_are_candidates() {
    let mut rng = Lcg(7);
    let mut cases = 0;
    for case in 0..2500 {
        let alpha = 2 + rng.below(3);
        let nq = 1 + rng.below(18);
        let q = random_tree(&mut rng, nq, alpha);
        let k = match rng.below(4) {
            0 => rng.below(3),
            1 => rng.below(nq + 3),
            _ => rng.below(nq + 6),
        };
        let mut t = q.clone();
        let ops = rng.below(k + 1);
        for _ in 0..ops {
            edit(&mut rng, &mut t, alpha);
        }
        let mut ld = LabelDict::new();
        let qt = q.parse(&mut ld);
        // collection: the edited tree plus unrelated trees, size-sorted
        let mut coll: Vec<(usize, N)> = vec![(0, t)];
        for j in 1..1 + rng.below(12) {
            let s = 1 + rng.below(20);
            coll.push((j, random_tree(&mut rng, s, alpha)));
        }
        coll.sort_by_key(|(_, n)| n.size()); // stable
        let target = coll.iter().position(|(j, _)| *j == 0).unwrap();
        let trees: Vec<ParsedTree> = coll.iter().map(|(_, n)| n.parse(&mut ld)).collect();
        let sizes: Vec<usize> = trees.iter().map(|t| t.count()).collect();
        let w = window(&sizes, qt.count(), k);
        assert!(w.contains(&target), "case {case}");
        let truth = ted_k(&TopDiffIndex::from_tree(&qt), &TopDiffIndex::from_tree(&trees[target]), k as i32);
        assert!(truth <= k as i32, "edit script longer than ops? case {case}");
        for mode in modes() {
            let mut src = PostingsSource::build(&trees, mode);
            let mut out = Vec::new();
            src.probe(&qt, k, w.clone(), &mut out);
            assert!(out.contains(&(target as u32)), "case {case} mode {mode:?} k {k} nq {nq}: lost the edited tree");
            src.set_scan_all(true);
            let mut out_scan = Vec::new();
            src.probe(&qt, k, w.clone(), &mut out_scan);
            assert_eq!(out, out_scan, "hybrid and full-scan evaluation differ");
            assert!(out.iter().all(|&c| w.contains(&(c as usize))));
            let mut d = out.clone();
            d.dedup();
            assert_eq!(d, out, "duplicates / unsorted");
        }
        cases += 1;
    }
    assert_eq!(cases, 2500);
}

#[test]
fn candidates_contain_all_true_results() {
    let mut rng = Lcg(99);
    for round in 0..40 {
        let alpha = 2 + rng.below(3);
        let mut ld = LabelDict::new();
        let mut ns: Vec<N> = (0..60)
            .map(|_| {
                let s = 1 + rng.below(13);
                random_tree(&mut rng, s, alpha)
            })
            .collect();
        ns.sort_by_key(N::size);
        let trees: Vec<ParsedTree> = ns.iter().map(|n| n.parse(&mut ld)).collect();
        let idx: Vec<TopDiffIndex> = trees.iter().map(TopDiffIndex::from_tree).collect();
        let engine_plain = SearchEngine::builder(&trees).build().unwrap();
        let mut sources: Vec<PostingsSource> = modes().iter().map(|&m| PostingsSource::build(&trees, m)).collect();
        sources.extend(modes().iter().map(|&m| {
            let mut s = PostingsSource::build(&trees, m);
            s.set_scan_all(true);
            s
        }));
        for qi in 0..15 {
            let qn = {
                let s = 1 + rng.below(13);
                random_tree(&mut rng, s, alpha)
            };
            let q = qn.parse(&mut ld);
            let k = rng.below(9);
            let qidx = TopDiffIndex::from_tree(&q);
            let w = engine_plain.size_window(q.count(), k);
            let truth: Vec<u32> = (0..trees.len() as u32)
                .filter(|&i| ted_k(&qidx, &idx[i as usize], k as i32) <= k as i32)
                .collect();
            let plain = engine_plain.query(qi, &q, k).results;
            assert_eq!(plain, truth);
            for src in &sources {
                let mut out = Vec::new();
                let info = src.probe(&q, k, w.clone(), &mut out);
                for t in &truth {
                    assert!(out.contains(t), "round {round} q {qi} k {k} {:?}: lost tree {t}", src.mode());
                }
                assert_eq!(info.fallback, q.count() <= k);
            }
            // engine with the source returns the same final results
            let mut b = SearchEngine::builder(&trees);
            b.candidate_source(PostingsSource::build(&trees, ProbeMode::All));
            let e = b.build().unwrap();
            assert_eq!(e.query(qi, &q, k).results, truth);
        }
    }
}

#[test]
fn vectors_match_naive() {
    let mut rng = Lcg(5);
    let mut ld = LabelDict::new();
    for _ in 0..200 {
        let s = 1 + rng.below(25);
        let n = random_tree(&mut rng, s, 3);
        let t = n.parse(&mut ld);
        // naive: flatten with parent/pre indices
        let mut pre: Vec<(usize, usize)> = vec![]; // (parent, subtree end)
        fn walk(n: &N, parent: usize, pre: &mut Vec<(usize, usize)>) {
            let me = pre.len();
            pre.push((parent, 0));
            for c in &n.c {
                walk(c, me, pre);
            }
            pre[me].1 = pre.len();
        }
        walk(&n, usize::MAX, &mut pre);
        let v = node_vectors(&t);
        assert_eq!(v.len(), pre.len());
        for (i, (_, vec)) in v.iter().enumerate() {
            let desc = pre[i].1 - i - 1;
            let mut anc = 0;
            let mut p = pre[i].0;
            while p != usize::MAX {
                anc += 1;
                p = pre[p].0;
            }
            let left = (0..i).filter(|&j| pre[j].1 <= i).count();
            let following = (pre[i].1..pre.len()).count();
            assert_eq!(*vec, [left as u32, anc as u32, following as u32, desc as u32]);
            assert_eq!(left + anc + following + desc, pre.len() - 1);
        }
    }
}
