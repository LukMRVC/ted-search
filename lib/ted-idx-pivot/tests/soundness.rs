//! Randomized soundness: the pivot source never drops a true result, the accept
//! filter never accepts a non-result, stored bytes are min(d, C), and the full
//! engine chain returns exactly the brute-force answer. Tiny alphabets and
//! small caps so that capped entries are frequent.

use std::rc::Rc;
use ted_idx_pivot::*;
use ted_search::*;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn random_bracket(rng: &mut Lcg, n: usize, labels: u8) -> String {
    let mut parent = vec![0usize; n];
    for i in 1..n {
        parent[i] = if rng.next() % 3 == 0 { i - 1 } else { rng.next() % i };
    }
    let lab: Vec<char> = (0..n).map(|_| (b'a' + (rng.next() % labels as usize) as u8) as char).collect();
    let mut ch = vec![vec![]; n];
    for i in 1..n {
        ch[parent[i]].push(i);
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
    emit(0, &ch, &lab, &mut s);
    s
}

/// Returns (window rows pruned by the source, pairs accepted) so the tests can
/// check they are not vacuous.
fn case(seed: u64, metric: PivotMetric, cap: u8, buckets: usize, labels: u8) -> (usize, usize) {
    let (mut pruned, mut accepted) = (0, 0);
    let mut rng = Lcg(seed);
    let mut ld = LabelDict::new();
    let mut data: Vec<ParsedTree> = (0..120)
        .map(|_| {
            let n = 1 + rng.next() % 16;
            parse_single(random_bracket(&mut rng, n, labels), &mut ld)
        })
        .collect();
    data.sort_by_key(|t| t.count());
    let queries: Vec<(usize, ParsedTree)> = (0..30)
        .map(|_| {
            let n = 1 + rng.next() % 16;
            (rng.next() % 9, parse_single(random_bracket(&mut rng, n, labels), &mut ld))
        })
        .collect();
    let params = PivotParams {
        m: 1 + rng.next() % 5,
        metric,
        cap,
        buckets,
        select_k: 3,
        sample_pairs: 200,
        candidates: 12,
        block_rows: 1 + rng.next() % 9,
        seed,
    };
    let idx = Rc::new(PivotIndex::build(&data, params.clone()));
    let tdi: Vec<TopDiffIndex> = data.iter().map(TopDiffIndex::from_tree).collect();

    // stored bytes are min(d(T, pivot), C)
    for t in 0..data.len() {
        let b = idx.bucket_of(t);
        for (i, &p) in idx.pivots(b).iter().enumerate() {
            let d = Rep::new(&data[t], metric).dist(&Rep::new(&data[p as usize], metric), 1000);
            assert_eq!(idx.stored(t, i) as u32, d.min(cap as u32), "stored t={t} i={i}");
        }
    }

    let plain = SearchEngine::builder(&data).build().unwrap();
    let src = idx.source();
    let acc = idx.accept_filter();
    for (qi, (k, q)) in queries.iter().enumerate() {
        let qt = TopDiffIndex::from_tree(q);
        let truth: Vec<u32> = (0..data.len() as u32)
            .filter(|&i| ted_k(&qt, &tdi[i as usize], *k as i32) <= *k as i32)
            .collect();
        let ctx = QueryCtx::new(qi, q, *k);
        let w = plain.size_window(ctx.size, *k);
        let mut cands = Vec::new();
        src.candidates(&ctx, w.clone(), &mut cands);
        assert!(cands.windows(2).all(|p| p[0] < p[1]));
        assert!(cands.iter().all(|&c| w.contains(&(c as usize))));
        pruned += w.len() - cands.len();
        for t in &truth {
            assert!(cands.binary_search(t).is_ok(), "seed {seed}: source dropped result {t} (q {qi}, k {k})");
        }
        if let Some(acc) = &acc {
            let mut f = acc.prepare(&ctx);
            for &c in &cands {
                if f.decide(&ctx, c) == Decision::Accept {
                    accepted += 1;
                    assert!(truth.binary_search(&c).is_ok(), "seed {seed}: accepted non-result {c}");
                }
            }
        }
    }

    // full chain: pivot source -> accept -> sed-struct -> verify
    let mut b = SearchEngine::builder(&data);
    b.candidate_source(idx.source());
    if let Some(a) = idx.accept_filter() {
        b.filter(a);
    }
    b.filter_boxed(
        create_sed_struct_algorithm(TraversalKind::ReversedPreorder, TraversalKind::Preorder)
            .into_filter(&data)
            .unwrap(),
    );
    let e = b.build().unwrap();
    for (qi, (k, q)) in queries.iter().enumerate() {
        assert_eq!(e.query(qi, q, *k).results, plain.query(qi, q, *k).results, "chain seed {seed}");
    }
    (pruned, accepted)
}

#[test]
fn sed_metric_is_sound() {
    let mut tot = (0, 0);
    for seed in 0..12 {
        for &(cap, buckets) in &[(2u8, 1usize), (4, 3), (7, 2), (255, 4)] {
            let (p, a) = case(seed, PivotMetric::Sed, cap, buckets, 2 + (seed % 2) as u8);
            tot = (tot.0 + p, tot.1 + a);
        }
    }
    assert!(tot.0 > 0, "no pruning at all: test is vacuous");
    assert_eq!(tot.1, 0, "SED metric must never accept");
}

#[test]
fn ted_metric_is_sound() {
    let mut tot = (0, 0);
    for seed in 0..12 {
        for &(cap, buckets) in &[(2u8, 1usize), (4, 3), (7, 2), (255, 4)] {
            let (p, a) = case(100 + seed, PivotMetric::Ted, cap, buckets, 2 + (seed % 2) as u8);
            tot = (tot.0 + p, tot.1 + a);
        }
    }
    eprintln!("ted: pruned {} accepted {}", tot.0, tot.1);
    assert!(tot.0 > 0 && tot.1 > 0, "test is vacuous: {tot:?}");
}

#[test]
fn accept_fires_on_easy_case() {
    // query == pivot: d(Q,p) = 0, so every tree with d(T,p) <= k is accepted
    let mut ld = LabelDict::new();
    let data: Vec<ParsedTree> = ["{a}", "{a{b}}", "{a{c}}", "{a{b}{c}}", "{x{y}{z}}"]
        .iter()
        .map(|s| parse_single(s.to_string(), &mut ld))
        .collect();
    let params = PivotParams { m: 5, metric: PivotMetric::Ted, cap: 10, candidates: 5, ..Default::default() };
    let idx = Rc::new(PivotIndex::build(&data, params));
    let mut b = SearchEngine::builder(&data);
    b.candidate_source(idx.source());
    b.filter(idx.accept_filter().unwrap());
    let e = b.build().unwrap();
    let o = e.query(0, &data[1], 1);
    assert_eq!(o.results, vec![0, 1, 2, 3]);
    assert!(o.stats.accepted >= 1);
}
