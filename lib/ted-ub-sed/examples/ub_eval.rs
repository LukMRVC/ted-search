//! Evaluation of the upper-bound accept filter on a dataset:
//!
//! ```text
//! cargo run --release -p ted-ub-sed --example ub_eval -- <trees_sorted.bracket> <query.csv> [max_queries]
//! ```
//!
//! For every pair that survives the `sed-struct` lower bound (traversals
//! reversed-preorder + preorder, as in the benchmarks) it computes the exact
//! bounded TED and the upper bound under several strategies and prints how
//! many true results each strategy accepts, how tight the bound is, and what
//! each strategy costs compared with verification. It also asserts soundness
//! on the real data: `UB >= TED` for every true result and no accept of a
//! non-result.

use std::path::PathBuf;
use std::time::Instant;

use ted_base::{LowerBoundMethod, TraversalKind, TraversalSelection};
use ted_lb_sed_struct::StringStructAlgorithm;
use ted_ub_sed::{traversal_upper_bound, upper_bound, MappingOpts, TreeRanks, UbScratch, UbStrategy};
use ted_verify::{ted_k, TopDiffIndex};
use tree_parsing::{parse_dataset, parse_queries, LabelDict};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: ub_eval <trees_sorted.bracket> <query.csv> [max_queries]");
        std::process::exit(1);
    }
    let max_q: usize = args.get(3).map_or(usize::MAX, |s| s.parse().unwrap());
    let mut ld = LabelDict::new();
    let data = parse_dataset(&PathBuf::from(&args[1]), &mut ld).expect("dataset");
    let queries = parse_queries(&PathBuf::from(&args[2]), &mut ld, ';').expect("queries");
    let sel = TraversalSelection {
        first: TraversalKind::ReversedPreorder,
        second: TraversalKind::Preorder,
    };
    let algo = StringStructAlgorithm::new(sel.first, sel.second);
    let pre = algo.preprocess(&data).unwrap();
    let sizes: Vec<usize> = data.iter().map(|t| t.count()).collect();

    // survivors of the lower bound
    struct Pair {
        q: usize,
        t: usize,
        lb: usize,
        ted: usize, // exact if <= k, else k + 1
    }
    let mut pairs: Vec<Pair> = Vec::new();
    let mut qpre = Vec::new();
    let mut window_total = 0usize;
    let t0 = Instant::now();
    for (qi, (k, q)) in queries.iter().enumerate().take(max_q) {
        let pq = algo.preprocess(std::slice::from_ref(q)).unwrap().remove(0);
        let n = q.count();
        let lo = sizes.partition_point(|&s| s < n.saturating_sub(*k));
        let hi = sizes.partition_point(|&s| s <= n + *k);
        window_total += hi - lo;
        for t in lo..hi {
            let lb = algo.lower_bound(&pq, &pre[t], *k);
            if lb <= *k {
                pairs.push(Pair { q: qi, t, lb, ted: 0 });
            }
        }
        qpre.push(pq);
    }
    let lb_ms = t0.elapsed().as_secs_f64() * 1e3;

    let t0 = Instant::now();
    let mut cur_q = usize::MAX;
    let mut qidx = None;
    for p in pairs.iter_mut() {
        if p.q != cur_q {
            cur_q = p.q;
            qidx = Some(TopDiffIndex::from_tree(&queries[p.q].1));
        }
        let k = queries[p.q].0 as i32;
        p.ted = ted_k(qidx.as_ref().unwrap(), &TopDiffIndex::from_tree(&data[p.t]), k) as usize;
    }
    let verify_ms = t0.elapsed().as_secs_f64() * 1e3;
    let results = pairs.iter().filter(|p| p.ted <= queries[p.q].0).count();
    println!(
        "queries {}  window {}  lb-survivors {}  true results {}  (lb pass {:.0} ms, verify of survivors {:.0} ms)",
        queries.len().min(max_q),
        window_total,
        pairs.len(),
        results,
        lb_ms,
        verify_ms
    );

    // What would recording the frontier for EVERY candidate cost? Two-row DP
    // vs frontier-recording DP on the first traversal of all window pairs,
    // measured back-to-back, twice (A B A B).
    {
        use ted_lb_sed_struct::align::{frontier_distance, FrontierScratch};
        use ted_lb_sed_struct::bounded_string_edit_distance_with_structure as two_row;
        let mut fs = FrontierScratch::new();
        let mut line = String::from("first-traversal DP over the whole window, ms (two-row / recording):");
        for _ in 0..2 {
            for recording in [false, true] {
                let t0 = Instant::now();
                let mut sum = 0usize;
                for (qi, (k, q)) in queries.iter().enumerate().take(max_q) {
                    let n = q.count();
                    let lo = sizes.partition_point(|&s| s < n.saturating_sub(*k));
                    let hi = sizes.partition_point(|&s| s <= n + *k);
                    let a = &qpre[qi].first_traversal;
                    for t in lo..hi {
                        let b = &pre[t].first_traversal;
                        let (x, y) = if a.len() <= b.len() { (a, b) } else { (b, a) };
                        let d = if recording { frontier_distance(x, y, *k, &mut fs) } else { two_row(x, y, *k) };
                        sum += usize::from(d <= *k);
                    }
                }
                line += &format!(" {:.0}{}", t0.elapsed().as_secs_f64() * 1e3, if recording { " |" } else { " /" });
                std::hint::black_box(sum);
            }
        }
        println!("{line}");
    }

    let st = |second_traversal, tighten, max_rungs, augment| UbStrategy {
        second_traversal,
        tighten,
        max_rungs,
        augment,
    };
    let strategies: Vec<(&str, UbStrategy)> = vec![
        ("first@k", st(false, false, 1, false)),
        ("both@k", st(true, false, 1, false)),
        ("both, lb|k", st(true, true, 2, false)),
        ("both, full ladder", st(true, true, 64, false)),
        ("first@k +augment", st(false, false, 1, true)),
        ("both@k +augment", st(true, false, 1, true)),
        ("both, lb|k +augment (default)", st(true, true, 2, true)),
        ("both, full ladder +augment", st(true, true, 64, true)),
    ];
    let mut scratch = UbScratch::default();
    let mut rq = TreeRanks::default();
    let mut rt = TreeRanks::default();
    println!("| strategy | accepted | of true results | exact (LB=UB) | alignments | time ms |");
    println!("|---|---:|---:|---:|---:|---:|");
    for (name, st) in &strategies {
        let st = st;
        let (mut acc, mut exact, mut aligns) = (0usize, 0usize, 0u64);
        let t0 = Instant::now();
        let mut cur_q = usize::MAX;
        for p in &pairs {
            let k = queries[p.q].0;
            if p.q != cur_q {
                cur_q = p.q;
                rq.compute(sel, &qpre[p.q]);
            }
            rt.compute(sel, &pre[p.t]);
            let r = upper_bound(&qpre[p.q], &mut rq, &pre[p.t], &mut rt, sel, k, p.lb, *st, &mut scratch);
            aligns += r.alignments as u64;
            if r.ub <= k {
                assert!(p.ted <= k, "FALSE ACCEPT q={} t={} ub={} k={k}", p.q, p.t, r.ub);
                assert!(r.ub >= p.ted, "UB < TED q={} t={}", p.q, p.t);
                acc += 1;
                exact += usize::from(r.ub == r.lb);
            }
        }
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        println!(
            "| {name} | {acc} | {:.1}% | {exact} | {aligns} | {ms:.0} |",
            100.0 * acc as f64 / results.max(1) as f64
        );
    }

    // Tightness on the true results: best UB over both traversals at a given
    // tolerance (k = the lower bound's own alignment, lb = the tightened one).
    let mut hist_k = [0usize; 8]; // UB - TED = 0,1,2,3,4,5..9,>=10, no alignment
    let mut hist_best = [0usize; 8];
    let mut slack_not_accepted = [0usize; 8];
    let bucket = |d: usize| match d {
        0..=4 => d,
        5..=9 => 5,
        _ => 6,
    };
    let mut cur_q = usize::MAX;
    for p in &pairs {
        let k = queries[p.q].0;
        if p.ted > k {
            continue;
        }
        if p.q != cur_q {
            cur_q = p.q;
            rq.compute(sel, &qpre[p.q]);
            rq.ensure_second(sel, &qpre[p.q]);
        }
        rt.compute(sel, &pre[p.t]);
        rt.ensure_second(sel, &pre[p.t]);
        let (q, t) = (&qpre[p.q], &pre[p.t]);
        let mut ub_at = |tol: usize, augment: bool| {
            let o = MappingOpts { want_mapping: false, augment_above: augment.then_some(0) };
            let a = traversal_upper_bound(&q.first_traversal, &t.first_traversal, &rq.first, &rt.first, tol, &mut scratch, o);
            let b = traversal_upper_bound(&q.second_traversal, &t.second_traversal, &rq.second, &rt.second, tol, &mut scratch, o);
            a.map_or(usize::MAX, |u| u.ub).min(b.map_or(usize::MAX, |u| u.ub))
        };
        let ub_k = ub_at(k, false);
        // best over the whole ladder of tolerances, with augmentation
        let mut ub_best = ub_at(k, true);
        let mut tol = p.lb;
        while tol < k {
            ub_best = ub_best.min(ub_at(tol, true));
            tol = 2 * tol + 1;
        }
        assert!(ub_k >= p.ted && ub_best >= p.ted, "UB < TED q={} t={}", p.q, p.t);
        hist_k[if ub_k == usize::MAX { 7 } else { bucket(ub_k - p.ted) }] += 1;
        hist_best[if ub_best == usize::MAX { 7 } else { bucket(ub_best - p.ted) }] += 1;
        if ub_best > k {
            slack_not_accepted[if ub_best == usize::MAX { 7 } else { bucket(ub_best - p.ted) }] += 1;
        }
    }
    println!("UB - TED on true results (0, 1, 2, 3, 4, 5-9, >=10, none):");
    println!("  plain: tolerance k (LB's alignment), both traversals:      {hist_k:?}");
    println!("  best: tolerance ladder + augmentation, both traversals:   {hist_best:?}");
    println!("  ... of those, results NOT accepted (best UB > k):         {slack_not_accepted:?}");
}
