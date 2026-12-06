//! `SedStructUbFilter` in the engine: identical result sets to brute force,
//! with and without its own lower-bound reject, and it really accepts.

use ted_search::*;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn random_bracket(rng: &mut Lcg, n: usize, alphabet: usize) -> String {
    let mut parent = vec![0usize; n];
    for i in 1..n {
        parent[i] = if rng.next() % 3 == 0 { i - 1 } else { rng.next() % i };
    }
    let lab: Vec<char> = (0..n).map(|_| (b'a' + (rng.next() % alphabet) as u8) as char).collect();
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

/// Relabel / delete-leaf style perturbation directly on the bracket string.
fn perturb(rng: &mut Lcg, s: &str) -> String {
    let mut b: Vec<u8> = s.bytes().collect();
    for _ in 0..1 + rng.next() % 3 {
        let letters: Vec<usize> = (0..b.len()).filter(|&i| b[i].is_ascii_lowercase()).collect();
        let at = letters[rng.next() % letters.len()];
        if rng.next() % 2 == 0 {
            b[at] = b'a' + (rng.next() % 3) as u8;
        } else {
            // insert a leaf child in front of the existing children
            b.splice(at + 1..at + 1, *b"{c}");
        }
    }
    String::from_utf8(b).unwrap()
}

#[test]
fn ub_accept_filter_agrees_with_bruteforce() {
    let mut rng = Lcg(2025);
    let mut ld = LabelDict::new();
    let mut strings: Vec<String> = Vec::new();
    for i in 0..260 {
        if i % 3 == 0 || strings.is_empty() {
            let n = 1 + rng.next() % 16;
            strings.push(random_bracket(&mut rng, n, 3));
        } else {
            let base = strings[rng.next() % strings.len()].clone();
            strings.push(perturb(&mut rng, &base));
        }
    }
    let mut data: Vec<ParsedTree> = strings.iter().map(|s| parse_single(s.clone(), &mut ld)).collect();
    data.sort_by_key(|t| t.count());
    let queries: Vec<(usize, ParsedTree)> = (0..60)
        .map(|i| {
            let s = if i % 2 == 0 {
                let at = rng.next() % strings.len();
                perturb(&mut rng, &strings[at])
            } else {
                let n = 1 + rng.next() % 16;
                random_bracket(&mut rng, n, 3)
            };
            (i % 8, parse_single(s, &mut ld))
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
    let total: usize = truth.iter().map(Vec::len).sum();
    assert!(total > 300, "{total}");

    let selections = [
        (TraversalKind::ReversedPreorder, TraversalKind::Preorder),
        (TraversalKind::Preorder, TraversalKind::Postorder),
        (TraversalKind::ReversedPostorder, TraversalKind::Postorder),
    ];
    for (first, second) in selections {
        // combined filter, accept-only filter alone, accept-only after lblint
        for variant in 0..3 {
            let mut b = SearchEngine::builder(&data);
            if variant == 2 {
                b.filter_boxed(create_algorithm::<LabelIntersectionFactory>().into_filter(&data).unwrap());
            }
            b.filter(SedStructUbFilter::new(first, second, &data, variant == 0).unwrap());
            let e = b.build().unwrap();
            let (mut accepted, mut rejected) = (0, 0);
            for (i, (k, q)) in queries.iter().enumerate() {
                let o = e.query(i, q, *k);
                assert_eq!(o.results, truth[i], "{first:?}/{second:?} variant {variant} query {i}");
                assert_eq!(o.stats.candidates, o.stats.rejected + o.stats.accepted + o.stats.verified);
                accepted += o.stats.accepted;
                rejected += o.stats.rejected;
            }
            assert!(accepted * 2 > total, "accepted only {accepted} of {total}");
            assert_eq!(rejected == 0, variant == 1);
        }
    }
}
