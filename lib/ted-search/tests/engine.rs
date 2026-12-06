//! Engine behaviour on a small random collection: every built-in lower bound
//! must give the same result set as "no filter" and as all-pairs `ted_k`;
//! custom sources/filters are exercised through the public traits.

use std::ops::Range;
use ted_search::*;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn random_bracket(rng: &mut Lcg, n: usize) -> String {
    let mut parent = vec![0usize; n];
    for i in 1..n {
        parent[i] = if rng.next() % 3 == 0 { i - 1 } else { rng.next() % i };
    }
    let lab: Vec<char> = (0..n).map(|_| (b'a' + (rng.next() % 3) as u8) as char).collect();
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

fn collection(rng: &mut Lcg, n: usize, ld: &mut LabelDict) -> Vec<ParsedTree> {
    let mut v: Vec<ParsedTree> = (0..n)
        .map(|_| {
            let sz = 1 + rng.next() % 14;
            parse_single(random_bracket(rng, sz), ld)
        })
        .collect();
    v.sort_by_key(|t| t.count()); // stable, like parse_dataset
    v
}

fn all_algorithms() -> Vec<(&'static str, Algorithm)> {
    let (f, s) = (TraversalKind::ReversedPreorder, TraversalKind::Preorder);
    vec![
        ("lblint", create_algorithm::<LabelIntersectionFactory>()),
        ("sed", create_sed_algorithm(f, s)),
        ("sed-exact", create_sed_exact_algorithm(f, s)),
        ("sed-struct", create_sed_struct_algorithm(f, s)),
        ("structural", create_algorithm::<StructuralFactory>()),
        ("bib", create_algorithm::<BinaryBranchFactory>()),
    ]
}

#[test]
fn all_methods_agree_with_bruteforce() {
    let mut rng = Lcg(42);
    let mut ld = LabelDict::new();
    let data = collection(&mut rng, 150, &mut ld);
    let queries: Vec<(usize, ParsedTree)> = (0..40)
        .map(|i| {
            let n = 1 + rng.next() % 14;
            (i % 7, parse_single(random_bracket(&mut rng, n), &mut ld))
        })
        .collect();

    // ground truth: ted_k on all pairs, no window, no filter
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
    assert!(truth.iter().any(|r| !r.is_empty()));

    let run = |engine: &SearchEngine| -> Vec<Vec<u32>> {
        queries.iter().enumerate().map(|(i, (k, q))| engine.query(i, q, *k).results).collect()
    };

    let none = SearchEngine::builder(&data).build().unwrap();
    assert_eq!(run(&none), truth, "none");
    for (name, algo) in all_algorithms() {
        let mut b = SearchEngine::builder(&data);
        b.filter_boxed(algo.into_filter(&data).unwrap());
        let e = b.build().unwrap();
        assert_eq!(run(&e), truth, "{name}");
        // counters are consistent
        for (i, (k, q)) in queries.iter().enumerate() {
            let s = e.query(i, q, *k).stats;
            assert_eq!(s.candidates, s.rejected + s.accepted + s.verified, "{name}");
            assert!(s.results >= s.accepted);
            assert!(s.candidates <= s.window);
        }
    }
    // prebuilt verification index gives the same answers
    let mut b = SearchEngine::builder(&data);
    b.prebuild_verify_index(true);
    assert_eq!(run(&b.build().unwrap()), truth, "prebuilt");
}

/// Source restricted to the ids that are really results (a sound subset
/// because it is a superset of the results) and a filter that accepts known
/// results: the engine must report the same set without ever calling TED.
struct OracleSource(Vec<Vec<u32>>);
impl CandidateSource for OracleSource {
    fn name(&self) -> &str {
        "oracle"
    }
    fn candidates(&self, q: &QueryCtx, w: Range<usize>, out: &mut Vec<u32>) {
        out.extend(self.0[q.id].iter().copied().filter(|&i| w.contains(&(i as usize))));
    }
}
struct AcceptAll;
impl PairFilter for AcceptAll {
    fn name(&self) -> &str {
        "accept-all"
    }
    fn prepare<'s>(&'s self, _q: &QueryCtx) -> Box<dyn QueryFilter + 's> {
        struct F;
        impl QueryFilter for F {
            fn decide(&mut self, _q: &QueryCtx, _id: u32) -> Decision {
                Decision::Accept
            }
        }
        Box::new(F)
    }
}

#[test]
fn custom_source_and_accepting_filter_are_chained() {
    let mut rng = Lcg(7);
    let mut ld = LabelDict::new();
    let data = collection(&mut rng, 80, &mut ld);
    let queries: Vec<(usize, ParsedTree)> = (0..10)
        .map(|_| {
            let n = 1 + rng.next() % 10;
            (3, parse_single(random_bracket(&mut rng, n), &mut ld))
        })
        .collect();
    let plain = SearchEngine::builder(&data).build().unwrap();
    let truth: Vec<Vec<u32>> =
        queries.iter().enumerate().map(|(i, (k, q))| plain.query(i, q, *k).results).collect();

    let mut b = SearchEngine::builder(&data);
    b.candidate_source(OracleSource(truth.clone()));
    b.filter(AcceptAll); // first Accept wins: LB below is never consulted
    b.filter_boxed(create_algorithm::<LabelIntersectionFactory>().into_filter(&data).unwrap());
    let e = b.build().unwrap();
    assert_eq!(e.describe(), "oracle>accept-all>LabelIntersection");
    for (i, (k, q)) in queries.iter().enumerate() {
        let o = e.query(i, q, *k);
        assert_eq!(o.results, truth[i]);
        assert_eq!(o.stats.verified, 0);
        assert_eq!(o.stats.accepted, truth[i].len());
    }
}

#[test]
fn window_and_unsorted_input() {
    let mut ld = LabelDict::new();
    let mk = |s: &str, ld: &mut LabelDict| parse_single(s.to_string(), ld);
    let data = vec![mk("{a}", &mut ld), mk("{a{b}}", &mut ld), mk("{a{b}{c}}", &mut ld), mk("{a{b}{c}{d}}", &mut ld)];
    let e = SearchEngine::builder(&data).build().unwrap();
    assert_eq!(e.size_window(2, 0), 1..2);
    assert_eq!(e.size_window(2, 1), 0..3);
    assert_eq!(e.size_window(10, 1), 4..4);
    assert_eq!(e.size_window(1, 100), 0..4);
    let bad = vec![mk("{a{b}}", &mut ld), mk("{a}", &mut ld)];
    assert!(SearchEngine::builder(&bad).build().is_err());
}
