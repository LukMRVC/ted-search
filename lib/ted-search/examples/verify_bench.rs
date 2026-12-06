//! Back-to-back comparison of the exact verifiers on the pairs that the
//! sed-struct filter leaves for verification.
//!
//! ```text
//! cargo run --release -p ted-search --example verify_bench -- <dataset_dir> [rounds] [max_queries]
//! ```
//!
//! `<dataset_dir>` holds `trees_sorted.bracket` and `query.csv`. For every
//! query the verified pairs are collected once (size window -> sed-struct with
//! reversed-preorder + preorder, as in `bench/run_bench.sh`), their postorder
//! indexes are built once, and then every verifier variant runs over the SAME
//! pairs in the same process, `rounds` times, in rotating order. Reported per
//! variant: the sum over the queries of the fastest round, the deterministic
//! work counters and (for the SED variants) the share of time spent in the
//! string tables. All variants must return identical distances (checked).

use std::path::PathBuf;
use std::time::Instant;

use ted_search::{
    create_sed_struct_algorithm, parse_dataset, parse_queries, Decision, LabelDict, QueryCtx,
    SearchEngine, TraversalKind,
};
use ted_verify::{ted_k, ted_k_budget, ted_k_counted, BudgetConfig, Counters, TopDiffIndex, Workspace};

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}
extern "C" {
    fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
}

/// CPU time of this thread in ns (Linux `CLOCK_THREAD_CPUTIME_ID`): unlike
/// wall time it does not count the time the thread was descheduled, which
/// matters on a machine that is shared with other jobs.
fn cpu_ns() -> u64 {
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: plain libc call with a valid out pointer.
    unsafe { clock_gettime(3, &mut ts) };
    ts.sec as u64 * 1_000_000_000 + ts.nsec as u64
}

struct Variant {
    name: &'static str,
    cfg: Option<BudgetConfig>, // None = foundation ted_k
    best_ns: u64,
    counters: Counters,
    timed_ns: u64,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: verify_bench <dataset_dir> [rounds=3] [max_queries]");
        std::process::exit(1);
    }
    let dir = PathBuf::from(&args[1]);
    let rounds: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3);
    let max_queries: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);

    let mut ld = LabelDict::new();
    let data = parse_dataset(&dir.join("trees_sorted.bracket"), &mut ld).expect("dataset");
    let queries = parse_queries(&dir.join("query.csv"), &mut ld, ';').expect("queries");
    let filter = create_sed_struct_algorithm(TraversalKind::ReversedPreorder, TraversalKind::Preorder)
        .into_filter(&data)
        .expect("filter");
    let engine = SearchEngine::builder(&data).build().expect("engine");

    let v = |name, cfg| Variant { name, cfg, best_ns: 0, counters: Counters::default(), timed_ns: 0 };
    let c = |preorder, postorder, structural, cell_budget, adaptive| BudgetConfig { preorder, postorder, structural, cell_budget, adaptive };
    let mut variants = vec![
        v("topdiff (foundation)", None),
        v("topdiff-ws (workspace, node-count budgets)", Some(BudgetConfig::TRIVIAL)),
        v("post, plain, cells", Some(c(false, true, false, true, false))),
        v("post, structural, cells", Some(c(false, true, true, true, false))),
        v("post, plain, pair budgets only", Some(c(false, true, false, false, false))),
        v("pre, plain, pair budgets only", Some(c(true, false, false, false, false))),
        v("pre+post, plain, cells", Some(c(true, true, false, true, false))),
        v("pre+post, structural, cells", Some(BudgetConfig::SED_ALL)),
        v("post, plain, cells, adaptive", Some(c(false, true, false, true, true))),
    ];

    let mut ws = Workspace::new();
    let (mut pairs, mut results, mut index_ns) = (0u64, 0u64, 0u64);
    let (mut f_sub, mut f_cells) = (0u64, 0u64);
    for (qi, (k, q)) in queries.iter().enumerate().take(max_queries) {
        let ctx = QueryCtx::new(qi, q, *k);
        let mut qf = filter.prepare(&ctx);
        let ids: Vec<u32> = engine
            .size_window(ctx.size, *k)
            .map(|i| i as u32)
            .filter(|&id| qf.decide(&ctx, id) == Decision::Verify)
            .collect();
        let t = Instant::now();
        let qidx = TopDiffIndex::from_tree(q);
        let idx: Vec<TopDiffIndex> = ids.iter().map(|&id| TopDiffIndex::from_tree(&data[id as usize])).collect();
        index_ns += t.elapsed().as_nanos() as u64;
        let kk = *k as i32;
        pairs += ids.len() as u64;

        // reference distances + foundation counters (untimed)
        let want: Vec<i32> = idx
            .iter()
            .map(|t| {
                let (d, s, c) = ted_k_counted(&qidx, t, kk);
                f_sub += s;
                f_cells += c;
                d
            })
            .collect();
        results += want.iter().filter(|&&d| d <= kk).count() as u64;

        // counters + SED time share (one extra pass per variant, timed with the
        // per-call clock on)
        for var in variants.iter_mut() {
            if let Some(cfg) = var.cfg {
                ws.counters = Counters::default();
                ws.time_sed = true;
                let t = Instant::now();
                for (t2, &w) in idx.iter().zip(&want) {
                    let d = ted_k_budget(&mut ws, &qidx, t2, kk, cfg);
                    assert_eq!(d, w, "{} differs from foundation on query {qi}", var.name);
                }
                var.timed_ns += t.elapsed().as_nanos() as u64;
                var.counters.add(&ws.counters);
                ws.time_sed = false;
            }
        }

        // timing rounds, rotating start
        let nv = variants.len();
        let mut best = vec![u64::MAX; nv];
        for r in 0..rounds {
            for o in 0..nv {
                let vi = (o + r) % nv;
                let t = cpu_ns();
                let mut acc = 0i64;
                match variants[vi].cfg {
                    None => {
                        for t2 in &idx {
                            acc += ted_k(&qidx, t2, kk) as i64;
                        }
                    }
                    Some(cfg) => {
                        for t2 in &idx {
                            acc += ted_k_budget(&mut ws, &qidx, t2, kk, cfg) as i64;
                        }
                    }
                }
                std::hint::black_box(acc);
                best[vi] = best[vi].min(cpu_ns() - t);
            }
        }
        for (var, b) in variants.iter_mut().zip(best) {
            var.best_ns += b;
        }
    }

    let ms = |ns: u64| ns as f64 / 1e6;
    println!(
        "dataset {}: {} queries, {} verified pairs, {} results, index build {:.1} ms (same for all variants, not in the times below), best of {} rounds",
        dir.file_name().unwrap().to_string_lossy(),
        queries.len().min(max_queries),
        pairs,
        results,
        ms(index_ns),
        rounds
    );
    println!("| variant | verify CPU ms | vs foundation | subproblems | fd cells | relevant pairs | sed cells | sed early rejects | sed skipped | time split sed/scan/dp |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---|");
    let base = variants[0].best_ns.max(1) as f64;
    for var in &variants {
        let c = &var.counters;
        if var.cfg.is_none() {
            println!("| {} | {:.1} | 1.00 | {} | {} | - | - | - | - | - |", var.name, ms(var.best_ns), f_sub, f_cells);
        } else {
            println!(
                "| {}{} | {:.1} | {:.2} | {} | {} | {} | {} | {} | {} | {:.0}% / {:.0}% / {:.0}% |",
                var.name,
                if var.cfg == Some(BudgetConfig::SED) { " = **topdiff-sed**" } else { "" },
                ms(var.best_ns),
                var.best_ns as f64 / base,
                c.subproblems,
                c.fd_cells,
                c.relevant_pairs,
                c.sed_cells,
                c.sed_rejects,
                c.sed_skipped,
                100.0 * c.sed_ns as f64 / var.timed_ns.max(1) as f64,
                100.0 * c.scan_ns as f64 / var.timed_ns.max(1) as f64,
                100.0 * c.dp_ns as f64 / var.timed_ns.max(1) as f64
            );
        }
    }
}
