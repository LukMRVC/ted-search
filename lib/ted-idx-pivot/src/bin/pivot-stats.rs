//! Diagnostics for the pivot table on one dataset: distribution of the stored
//! pivot distances d(T,p), of sampled within-window pairwise distances, the
//! fraction of the size window pruned by pivots alone and block skipping.
//!
//! usage: pivot-stats <dataset_dir> [ted|sed] [m] [buckets] [cap] [pairs]

use std::rc::Rc;
use std::time::Instant;

use ted_idx_pivot::*;
use ted_search::*;

fn quantiles(v: &mut [u32]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.sort_unstable();
    let q = |f: f64| v[((v.len() - 1) as f64 * f) as usize];
    format!(
        "min {} p10 {} p25 {} p50 {} p75 {} p90 {} max {}",
        q(0.0),
        q(0.1),
        q(0.25),
        q(0.5),
        q(0.75),
        q(0.9),
        q(1.0)
    )
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&a[1]);
    let metric = match a.get(2).map(|s| s.as_str()) {
        Some("ted") => PivotMetric::Ted,
        _ => PivotMetric::Sed,
    };
    let m: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(16);
    let buckets: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
    let cap: u8 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(255);
    let npairs: usize = a.get(6).and_then(|s| s.parse().ok()).unwrap_or(2000);

    let mut ld = LabelDict::new();
    let data = parse_dataset(&dir.join("trees_sorted.bracket"), &mut ld).expect("dataset");
    let queries = parse_queries(&dir.join("query.csv"), &mut ld, ';').expect("queries");
    let mut ks: Vec<usize> = queries.iter().map(|q| q.0).collect();
    ks.sort_unstable();
    let k = ks[ks.len() / 2];
    let sizes: Vec<usize> = data.iter().map(|t| t.count()).collect();
    println!("dataset {} trees {} median k {k} metric {metric:?} m {m} buckets {buckets} cap {cap}", dir.display(), data.len());

    let t = Instant::now();
    let idx = Rc::new(PivotIndex::build(
        &data,
        PivotParams { m, metric, cap, buckets, select_k: k, ..Default::default() },
    ));
    println!("build {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let mean_pruned: f64 =
        idx.reports.iter().map(|r| r.sampled_pruned).sum::<f64>() / idx.reports.len() as f64;
    println!("selection: sampled within-window pairs pruned (mean over buckets) {:.2}%", 100.0 * mean_pruned);

    // stored d(T, p)
    let mut all: Vec<u32> = (0..data.len()).flat_map(|t| (0..m).map(move |i| (t, i))).map(|(t, i)| idx.stored(t, i) as u32).collect();
    let capped = all.iter().filter(|&&v| v == cap as u32).count();
    println!("d(T,p) stored: {}  capped {:.1}%", quantiles(&mut all), 100.0 * capped as f64 / all.len() as f64);
    // spread of d(T,p) inside one size window (typical query size): per pivot IQR
    let mid = data.len() / 2;
    let w_lo = sizes.partition_point(|&s| s + k < sizes[mid]);
    let w_hi = sizes.partition_point(|&s| s <= sizes[mid] + k);
    let b = idx.bucket_of(mid);
    let mut iqr = Vec::new();
    for i in 0..m {
        let mut v: Vec<u32> = (w_lo..w_hi).filter(|&t| idx.bucket_of(t) == b).map(|t| idx.stored(t, i) as u32).collect();
        v.sort_unstable();
        if v.len() > 4 {
            iqr.push(v[v.len() * 3 / 4] - v[v.len() / 4]);
        }
    }
    println!("window of median-size tree ({} rows): per-pivot IQR of d(T,p): {}", w_hi - w_lo, quantiles(&mut iqr));

    // sampled within-window pairs: metric distance and TED (capped)
    let mut s = 0x1234u64;
    let mut rnd = |n: usize| {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((s >> 33) as usize) % n.max(1)
    };
    let mut dm = Vec::new();
    let mut dt = Vec::new();
    let pc = 255u32;
    for _ in 0..npairs {
        let x = rnd(data.len());
        let lo = sizes.partition_point(|&s| s + k < sizes[x]);
        let hi = sizes.partition_point(|&s| s <= sizes[x] + k);
        let y = lo + rnd(hi - lo);
        let (rx, ry) = (Rep::new(&data[x], PivotMetric::Sed), Rep::new(&data[y], PivotMetric::Sed));
        dm.push(rx.dist(&ry, pc));
        if sizes[x] <= 400 {
            let d = ted_k(&TopDiffIndex::from_tree(&data[x]), &TopDiffIndex::from_tree(&data[y]), pc as i32);
            dt.push(d as u32);
        }
    }
    let le = |v: &[u32]| 100.0 * v.iter().filter(|&&d| d <= k as u32).count() as f64 / v.len().max(1) as f64;
    println!("pairs in size window: delta(sed) {} (<=k {:.1}%)", quantiles(&mut dm.clone()), le(&dm));
    println!("pairs in size window: TED(cap {pc}) {} (<=k {:.1}%, n={})", quantiles(&mut dt.clone()), le(&dt), dt.len());

    // window pruned by pivots alone, block skipping
    let plain = SearchEngine::builder(&data).build().unwrap();
    let src = idx.source();
    let (mut win, mut cand) = (0usize, 0usize);
    let t = Instant::now();
    for (qi, (k, q)) in queries.iter().enumerate() {
        let ctx = QueryCtx::new(qi, q, *k);
        let w = plain.size_window(ctx.size, *k);
        let mut out = Vec::new();
        src.candidates(&ctx, w.clone(), &mut out);
        win += w.len();
        cand += out.len();
    }
    let (sc, sk) = (idx.blocks_scanned.get(), idx.blocks_skipped.get());
    println!(
        "queries: window {win} pivot candidates {cand} pruned {:.2}%  blocks skipped {:.1}% of {}  source time {:.0} ms",
        100.0 * (win - cand) as f64 / win.max(1) as f64,
        100.0 * sk as f64 / (sc + sk).max(1) as f64,
        sc + sk,
        t.elapsed().as_secs_f64() * 1e3
    );
}
