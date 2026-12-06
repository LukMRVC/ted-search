//! Every verifier must give the engine exactly the result set of brute-force
//! `ted_k` on all pairs, with and without a filter in front, and for
//! thresholds from 0 to larger than the trees.

use ted_search::*;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn random_bracket(rng: &mut Lcg, n: usize, alpha: usize) -> String {
    let mut parent = vec![0usize; n];
    for i in 1..n {
        parent[i] = if rng.next() % 3 == 0 { i - 1 } else { rng.next() % i };
    }
    let lab: Vec<char> = (0..n).map(|_| (b'a' + (rng.next() % alpha) as u8) as char).collect();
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

#[test]
fn verifiers_agree_with_bruteforce() {
    let mut rng = Lcg(0x0003_0003);
    let mut ld = LabelDict::new();
    let mut data: Vec<ParsedTree> = (0..300)
        .map(|_| {
            let n = 1 + rng.next() % 40;
            parse_single(random_bracket(&mut rng, n, 3), &mut ld)
        })
        .collect();
    data.sort_by_key(|t| t.count());
    let queries: Vec<(usize, ParsedTree)> = (0..60)
        .map(|i| {
            let n = 1 + rng.next() % 40;
            ([0, 1, 2, 3, 5, 8, 13, 21, 34, 60][i % 10], parse_single(random_bracket(&mut rng, n, 3), &mut ld))
        })
        .collect();

    let idx: Vec<TopDiffIndex> = data.iter().map(TopDiffIndex::from_tree).collect();
    let truth: Vec<Vec<u32>> = queries
        .iter()
        .map(|(k, q)| {
            let qi = TopDiffIndex::from_tree(q);
            (0..data.len() as u32)
                .filter(|&i| ted_k(&qi, &idx[i as usize], *k as i32) <= *k as i32)
                .collect()
        })
        .collect();
    assert!(truth.iter().map(|r| r.len()).sum::<usize>() > 500);

    for verifier in [Verifier::TopDiff, Verifier::TopDiffWs, Verifier::TopDiffSed] {
        for filtered in [false, true] {
            for prebuilt in [false, true] {
                let mut b = SearchEngine::builder(&data);
                if filtered {
                    let algo = create_sed_struct_algorithm(TraversalKind::ReversedPreorder, TraversalKind::Preorder);
                    b.filter_boxed(algo.into_filter(&data).unwrap());
                }
                b.prebuild_verify_index(prebuilt);
                b.verifier(verifier);
                let e = b.build().unwrap();
                let mut work = 0u64;
                for (i, (k, q)) in queries.iter().enumerate() {
                    let out = e.query(i, q, *k);
                    assert_eq!(out.results, truth[i], "{verifier:?} filtered={filtered} query {i} k={k}");
                    work += out.stats.verify_work.cells;
                }
                assert!(work > 0, "{verifier:?}: no work counted");
            }
        }
    }
}
