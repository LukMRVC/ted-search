//! Soundness of the segment index.
//!
//! (a1) Claims 1-3 of docs/struct-segments.md checked directly on explicit
//!      edit mappings (random edit scripts applied to random trees).
//! (a2) The source returns the edited tree for every threshold >= number of
//!      edit operations, in every configuration.
//! (b)  On random collections the candidate set contains every tree with
//!      `ted_k <= k`, and the engine with the source returns exactly the
//!      brute-force result.

use std::collections::HashMap;

use ted_idx_segments::{level_for_k, seg_start, Pre, ProbeMode, SegmentConfig, SegmentSource};
use ted_search::{
    parse_single, ted_k, CandidateSource, LabelDict, ParsedTree, QueryCtx, SearchEngine, TopDiffIndex,
};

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

/// Test-side tree with node identities that survive edit operations.
#[derive(Clone, Debug)]
struct Node {
    id: u32,
    label: u8,
    ch: Vec<Node>,
}

fn count(t: &Node) -> usize {
    1 + t.ch.iter().map(count).sum::<usize>()
}

fn nth_mut<'a>(t: &'a mut Node, idx: &mut usize) -> Option<&'a mut Node> {
    if *idx == 0 {
        return Some(t);
    }
    *idx -= 1;
    for c in t.ch.iter_mut() {
        if let Some(n) = nth_mut(c, idx) {
            return Some(n);
        }
    }
    None
}

/// Delete the node with preorder rank `target >= 1`: its children take its
/// place among its siblings. `next` = rank of `node` on entry.
fn delete_at(node: &mut Node, next: &mut usize, target: usize) -> bool {
    let mut c = 0;
    while c < node.ch.len() {
        *next += 1;
        if *next == target {
            let removed = node.ch.remove(c);
            for (o, g) in removed.ch.into_iter().enumerate() {
                node.ch.insert(c + o, g);
            }
            return true;
        }
        if delete_at(&mut node.ch[c], next, target) {
            return true;
        }
        c += 1;
    }
    false
}

/// Preorder (or mirrored preorder) list of (id, label).
fn flat(t: &Node, mirrored: bool, out: &mut Vec<(u32, u8)>) {
    out.push((t.id, t.label));
    if mirrored {
        t.ch.iter().rev().for_each(|c| flat(c, mirrored, out));
    } else {
        t.ch.iter().for_each(|c| flat(c, mirrored, out));
    }
}

fn bracket(t: &Node, out: &mut String) {
    out.push('{');
    out.push((b'a' + t.label) as char);
    t.ch.iter().for_each(|c| bracket(c, out));
    out.push('}');
}

fn parse(t: &Node, ld: &mut LabelDict) -> ParsedTree {
    let mut s = String::new();
    bracket(t, &mut s);
    parse_single(s, ld)
}

/// shape 0: random recursive, 1: deep (mostly chains), 2: flat (mostly stars)
fn random_tree(rng: &mut Lcg, n: usize, alphabet: usize, shape: usize, next_id: &mut u32) -> Node {
    let mut parent = vec![0usize; n];
    for (i, p) in parent.iter_mut().enumerate().skip(1) {
        *p = match shape {
            0 => rng.below(i),
            1 => if rng.below(5) == 0 { rng.below(i) } else { i - 1 },
            _ => if rng.below(5) == 0 { rng.below(i) } else { 0 },
        };
    }
    let mut ch = vec![vec![]; n];
    for i in 1..n {
        ch[parent[i]].push(i);
    }
    fn make(i: usize, ch: &[Vec<usize>], rng: &mut Lcg, alphabet: usize, next_id: &mut u32) -> Node {
        let id = *next_id;
        *next_id += 1;
        let label = rng.below(alphabet) as u8;
        Node { id, label, ch: ch[i].iter().map(|&c| make(c, ch, rng, alphabet, next_id)).collect() }
    }
    make(0, &ch, rng, alphabet, next_id)
}

/// One random unit-cost edit operation (relabel / delete / insert), done as a
/// proper tree edit. May be a no-op (relabel to the same label, delete on a
/// single-node tree); TED to the previous tree is <= 1 in every case.
fn random_edit(t: &mut Node, rng: &mut Lcg, alphabet: usize, next_id: &mut u32) {
    let n = count(t);
    match rng.below(3) {
        0 => {
            let mut i = rng.below(n);
            nth_mut(t, &mut i).unwrap().label = rng.below(alphabet) as u8;
        }
        1 => {
            if n == 1 {
                return;
            }
            let i = rng.below(n);
            if i == 0 {
                // the root can only be deleted if the result is still a tree
                if t.ch.len() == 1 {
                    *t = t.ch.pop().unwrap();
                }
            } else {
                let mut next = 0;
                assert!(delete_at(t, &mut next, i));
            }
        }
        _ => {
            let id = *next_id;
            *next_id += 1;
            let label = rng.below(alphabet) as u8;
            let i = rng.below(n + 1);
            if i == n {
                // new root above the old one
                let old = std::mem::replace(t, Node { id, label, ch: vec![] });
                t.ch.push(old);
            } else {
                let mut i = i;
                let p = nth_mut(t, &mut i).unwrap();
                let c = p.ch.len();
                let a = rng.below(c + 1);
                let b = a + rng.below(c - a + 1);
                let adopted: Vec<Node> = p.ch.drain(a..b).collect();
                p.ch.insert(a, Node { id, label, ch: adopted });
            }
        }
    }
}

/// A random pair (T, Q) where Q is T after `ops` random edit operations.
fn random_pair(rng: &mut Lcg, case: usize) -> (Node, Node, usize, usize) {
    let alphabet = 1 + rng.below(3);
    let shape = case % 3;
    let n = match rng.below(4) {
        0 => 1 + rng.below(6),
        1 => 1 + rng.below(20),
        _ => 8 + rng.below(56),
    };
    let ops = match rng.below(6) {
        0 => 0,
        1 | 2 | 3 => rng.below(5),
        4 => rng.below(12),
        _ => rng.below(n + 8),
    };
    let mut next_id = 0u32;
    let t = random_tree(rng, n, alphabet, shape, &mut next_id);
    let mut q = t.clone();
    for _ in 0..ops {
        random_edit(&mut q, rng, alphabet, &mut next_id);
    }
    (t, q, ops, alphabet)
}

/// (a1) Claims 1-3 on the explicit mapping "same node identity".
#[test]
fn claims_hold_on_explicit_mappings() {
    let mut rng = Lcg(0xC1A1);
    let mut ld = LabelDict::new();
    let (mut checked_segments, mut checked_pairs, mut exact_untouched) = (0usize, 0usize, 0usize);
    for case in 0..6000 {
        let (t, q, ops, _) = random_pair(&mut rng, case);
        let (pt, pq) = (parse(&t, &mut ld), parse(&q, &mut ld));
        for mirrored in [false, true] {
            let (mut ft, mut fq) = (vec![], vec![]);
            flat(&t, mirrored, &mut ft);
            flat(&q, mirrored, &mut fq);
            let (pre_t, pre_q) = (Pre::new(&pt, mirrored), Pre::new(&pq, mirrored));
            assert_eq!(pre_t.len(), ft.len());
            assert_eq!(pre_q.len(), fq.len());
            let pos_q: HashMap<u32, usize> = fq.iter().enumerate().map(|(i, &(id, _))| (id, i)).collect();
            // cost of the mapping
            let mapped = ft.iter().filter(|(id, _)| pos_q.contains_key(id)).count();
            let relabels = ft.iter().filter(|(id, l)| pos_q.get(id).is_some_and(|&p| fq[p].1 != *l)).count();
            let cost = (ft.len() - mapped) + (fq.len() - mapped) + relabels;
            assert!(cost <= ops, "an edit script of {ops} ops gave a mapping of cost {cost}");
            let (n, nq) = (ft.len(), fq.len());
            let big_d = nq as i64 - n as i64;
            // the threshold: the cost itself and some slack above it
            for k in [cost, cost + 1, cost + rng.below(8)] {
                // every level with enough segments, not only the minimal one
                for level in level_for_k(k)..level_for_k(k) + 2 {
                    let m = 1usize << level;
                    if n < m {
                        continue;
                    }
                    let (mut untouched, mut good) = (0usize, false);
                    for j in 0..m {
                        let (p, e) = (seg_start(n, level, j), seg_start(n, level, j + 1));
                        assert!(p < e);
                        // untouched: all mapped, labels equal, images consecutive
                        let img: Option<Vec<usize>> = (p..e)
                            .map(|i| pos_q.get(&ft[i].0).copied().filter(|&x| fq[x].1 == ft[i].1))
                            .collect();
                        let Some(img) = img else { continue };
                        if img.windows(2).any(|w| w[1] != w[0] + 1) {
                            continue;
                        }
                        untouched += 1;
                        let qpos = img[0];
                        let d = qpos as i64 - p as i64;
                        // Claim 2: identical (label, clipped size) sequences
                        for (off, i) in (p..e).enumerate() {
                            let x = qpos + off;
                            assert_eq!(pre_t.label[i], pre_q.label[x]);
                            let ct = (i + (pre_t.size[i] as usize) < e).then_some(pre_t.size[i]);
                            let cq = (x + (pre_q.size[x] as usize) < qpos + (e - p)).then_some(pre_q.size[x]);
                            assert_eq!(ct, cq, "clipped sizes differ: case {case} level {level} seg {j}");
                        }
                        assert_eq!(pre_t.frag_hash_direct(p, e), pre_q.frag_hash_direct(qpos, qpos + e - p));
                        // Claim 3: shift and four regions of the first node
                        assert!(d.abs() + (big_d - d).abs() <= k as i64);
                        let (dt, st) = (pre_t.depth[p] as i64, pre_t.size[p] as i64);
                        let (dq, sq) = (pre_q.depth[qpos] as i64, pre_q.size[qpos] as i64);
                        let l1 = (dt - dq).abs()
                            + ((p as i64 - dt) - (qpos as i64 - dq)).abs()
                            + (st - sq).abs()
                            + ((n as i64 - p as i64 - st) - (nq as i64 - qpos as i64 - sq)).abs();
                        assert!(l1 <= k as i64, "region L1 {l1} > k {k}");
                        good |= d.abs() <= j as i64 && (big_d - d).abs() <= (m - 1 - j) as i64;
                        checked_segments += 1;
                    }
                    // Claim 1 (counting form) and the multi-match-aware refinement
                    assert!(untouched + cost >= m, "case {case}: {untouched} untouched of {m}, cost {cost}");
                    assert!(good, "case {case}: no untouched segment at a multi-match-aware shift");
                    if untouched + cost == m {
                        exact_untouched += 1;
                    }
                    checked_pairs += 1;
                }
            }
        }
    }
    // the test must not be vacuous
    assert!(checked_pairs > 10_000, "{checked_pairs}");
    assert!(checked_segments > 50_000, "{checked_segments}");
    assert!(exact_untouched > 500, "{exact_untouched}");
}

fn window(sizes: &[usize], nq: usize, k: usize) -> std::ops::Range<usize> {
    let lo = sizes.partition_point(|&s| s < nq.saturating_sub(k));
    let hi = sizes.partition_point(|&s| s <= nq + k);
    lo..hi.max(lo)
}

fn configs() -> Vec<SegmentConfig> {
    let mut v = Vec::new();
    for max_level in [0, 2, 4, 7] {
        for mirror in [false, true] {
            for mode in [ProbeMode::Auto, ProbeMode::Probe, ProbeMode::Scan] {
                v.push(SegmentConfig { max_level, mirror, mode, ..Default::default() });
            }
        }
    }
    v.push(SegmentConfig { payload_test: false, ..Default::default() });
    v.push(SegmentConfig { count_filter: false, ..Default::default() });
    for extra_levels in [1, 2, 5] {
        for mirror in [false, true] {
            v.push(SegmentConfig { extra_levels, mirror, ..Default::default() });
        }
    }
    v.push(SegmentConfig { extra_levels: 3, max_level: 4, mode: ProbeMode::Scan, ..Default::default() });
    v.push(SegmentConfig { min_seg_len: 2, ..Default::default() });
    v.push(SegmentConfig { min_seg_len: 4, extra_levels: 2, mirror: true, ..Default::default() });
    v
}

/// (a2) The source returns the edited tree.
#[test]
fn source_returns_edited_tree() {
    let mut rng = Lcg(0x5E65);
    let mut ld = LabelDict::new();
    let cfgs = configs();
    let (mut filtered_cases, mut pruned) = (0usize, 0usize);
    for case in 0..4000 {
        let (t, q, ops, alphabet) = random_pair(&mut rng, case);
        // collection: T, a few distractors derived from T and Q, and Q itself
        let mut next_id = 1_000_000u32;
        let mut nodes = vec![t.clone(), q.clone()];
        for i in 0..4 {
            let mut x = if i % 2 == 0 { t.clone() } else { q.clone() };
            for _ in 0..1 + rng.below(4) {
                random_edit(&mut x, &mut rng, alphabet, &mut next_id);
            }
            nodes.push(x);
        }
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by_key(|&i| count(&nodes[i]));
        let trees: Vec<ParsedTree> = order.iter().map(|&i| parse(&nodes[i], &mut ld)).collect();
        let sizes: Vec<usize> = trees.iter().map(|t| t.count()).collect();
        let t_id = order.iter().position(|&i| i == 0).unwrap() as u32;
        let q_id = order.iter().position(|&i| i == 1).unwrap() as u32;
        let query = parse(&q, &mut ld);
        let ks = [ops, ops + rng.below(3), ops + rng.below(20), sizes[sizes.len() - 1] + ops + 3];
        let sources: Vec<SegmentSource> = if case % 8 == 0 {
            cfgs.iter().map(|c| SegmentSource::build(&trees, *c)).collect()
        } else {
            let c = cfgs[rng.below(cfgs.len())];
            vec![SegmentSource::build(&trees, c)]
        };
        for &k in &ks {
            let ctx = QueryCtx::new(0, &query, k);
            let w = window(&sizes, ctx.size, k);
            let mut by_mode: HashMap<(u32, bool), Vec<u32>> = HashMap::new();
            for (si, src) in sources.iter().enumerate() {
                let mut out = Vec::new();
                src.candidates(&ctx, w.clone(), &mut out);
                assert!(out.windows(2).all(|x| x[0] < x[1]), "sorted, no duplicates");
                assert!(out.iter().all(|&c| w.contains(&(c as usize))));
                assert!(out.contains(&t_id), "case {case} k {k} ops {ops} cfg {si}: edited tree lost");
                assert!(out.contains(&q_id), "case {case} k {k}: the query itself was lost");
                if sources.len() > 1 && si < 24 {
                    // Auto / Probe / Scan are three evaluations of the same predicate
                    let key = ((si / 6) as u32, (si / 3) % 2 == 1);
                    let e = by_mode.entry(key).or_insert_with(|| out.clone());
                    assert_eq!(*e, out, "probe modes disagree: case {case} k {k} cfg {si}");
                }
                if si == 0 {
                    let level = level_for_k(k);
                    if sizes[t_id as usize] >= 1 << level {
                        filtered_cases += 1;
                    }
                    pruned += w.len() - out.len();
                }
            }
        }
    }
    assert!(filtered_cases > 2000, "too few non-fallback cases: {filtered_cases}");
    assert!(pruned > 0);
}

fn random_bracket(rng: &mut Lcg, n: usize, alphabet: usize) -> Node {
    let mut id = 0;
    let shape = rng.below(3);
    random_tree(rng, n, alphabet, shape, &mut id)
}

/// (b) Brute force on random collections.
#[test]
fn candidates_contain_all_results_bruteforce() {
    let cfgs = configs();
    let (mut total_window, mut total_cands, mut total_results) = (0usize, 0usize, 0usize);
    for seed in 0..6u64 {
        let mut rng = Lcg(1000 + seed);
        let mut ld = LabelDict::new();
        let alphabet = 2 + (seed as usize % 3);
        let max_n = [12, 20, 30, 40, 24, 60][seed as usize];
        // collection: random trees plus near-duplicates (so that results exist
        // also for larger trees)
        let mut nodes: Vec<Node> = Vec::new();
        for _ in 0..90 {
            let n = 1 + rng.below(max_n);
            nodes.push(random_bracket(&mut rng, n, alphabet));
        }
        let mut next_id = 1_000_000u32;
        for i in 0..140 {
            let mut x = nodes[i % 90].clone();
            for _ in 0..1 + rng.below(5) {
                random_edit(&mut x, &mut rng, alphabet, &mut next_id);
            }
            nodes.push(x);
        }
        let mut queries: Vec<(usize, ParsedTree)> = Vec::new();
        for i in 0..50 {
            let mut x = nodes[rng.below(nodes.len())].clone();
            for _ in 0..rng.below(4) {
                random_edit(&mut x, &mut rng, alphabet, &mut next_id);
            }
            let k = [0, 1, 2, 3, 4, 5, 7, 8, 11, 16][i % 10];
            queries.push((k, parse(&x, &mut ld)));
        }
        nodes.sort_by_key(count);
        let data: Vec<ParsedTree> = nodes.iter().map(|t| parse(t, &mut ld)).collect();
        let sizes: Vec<usize> = data.iter().map(|t| t.count()).collect();
        let idx: Vec<TopDiffIndex> = data.iter().map(TopDiffIndex::from_tree).collect();
        let truth: Vec<Vec<u32>> = queries
            .iter()
            .map(|(k, q)| {
                let qi = TopDiffIndex::from_tree(q);
                (0..data.len() as u32).filter(|&i| ted_k(&qi, &idx[i as usize], *k as i32) <= *k as i32).collect()
            })
            .collect();
        for (ci, cfg) in cfgs.iter().enumerate() {
            let src = SegmentSource::build(&data, *cfg);
            for (qi, (k, q)) in queries.iter().enumerate() {
                let ctx = QueryCtx::new(qi, q, *k);
                let w = window(&sizes, ctx.size, *k);
                let mut out = Vec::new();
                src.candidates(&ctx, w.clone(), &mut out);
                assert!(out.windows(2).all(|x| x[0] < x[1]));
                assert!(out.iter().all(|&c| w.contains(&(c as usize))));
                for r in &truth[qi] {
                    assert!(out.contains(r), "seed {seed} cfg {ci} query {qi} k {k}: result {r} missing");
                }
                if ci == 0 {
                    total_window += w.len();
                    total_cands += out.len();
                    total_results += truth[qi].len();
                }
            }
            // through the engine (no pair filter): exactly the brute-force result
            if ci % 5 == 0 {
                let mut b = SearchEngine::builder(&data);
                b.candidate_source(src);
                let e = b.build().unwrap();
                for (qi, (k, q)) in queries.iter().enumerate() {
                    assert_eq!(e.query(qi, q, *k).results, truth[qi], "engine: seed {seed} cfg {ci} query {qi}");
                }
            }
        }
    }
    assert!(total_results > 500, "{total_results}");
    assert!(total_cands < total_window, "the index never pruned anything");
    eprintln!("bruteforce: window {total_window}, candidates {total_cands}, results {total_results}");
}
