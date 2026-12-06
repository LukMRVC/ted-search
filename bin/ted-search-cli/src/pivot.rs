//! `--source pivot`: LAESA-style pivot table (crate `ted-idx-pivot`).

use std::rc::Rc;

use clap::ValueEnum;
use ted_idx_pivot::{PivotIndex, PivotMetric, PivotParams};
use ted_search::{ParsedTree, SearchEngineBuilder};

use crate::cli::Cli;

#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum PivotMetricOpt {
    /// Exact TED (reject and accept; expensive to build for large trees)
    Ted,
    /// max(SED(preorder), SED(postorder)) on labels: metric lower bound, reject only
    Sed,
}

/// Builds the pivot table and registers it as candidate source (and, with
/// `--pivot-accept`, the accept filter). Must run BEFORE the lower-bound
/// filter is added so that the accept filter comes first in the chain.
pub fn register<'a>(
    cli: &Cli,
    data: &'a [ParsedTree],
    queries: &[(usize, ParsedTree)],
    builder: &mut SearchEngineBuilder<'a>,
) -> Result<Rc<PivotIndex>, String> {
    let metric = match cli.pivot_metric {
        PivotMetricOpt::Ted => PivotMetric::Ted,
        PivotMetricOpt::Sed => PivotMetric::Sed,
    };
    if cli.pivot_accept && metric != PivotMetric::Ted {
        return Err("--pivot-accept needs --pivot-metric ted (SED cannot prove TED <= k)".into());
    }
    if cli.pivot_cap == 0 {
        return Err("--pivot-cap must be in 1..=255".into());
    }
    // the pivot selection optimises for the workload's typical (median) k
    let mut ks: Vec<usize> = queries.iter().map(|(k, _)| *k).collect();
    ks.sort_unstable();
    let select_k = ks.get(ks.len() / 2).copied().unwrap_or(1);
    let params = PivotParams {
        m: cli.pivots.max(1),
        metric,
        cap: cli.pivot_cap,
        buckets: cli.pivot_buckets.max(1),
        select_k,
        ..Default::default()
    };
    let idx = Rc::new(PivotIndex::build(data, params));
    let pruned: f64 = idx.reports.iter().map(|r| r.sampled_pruned).sum::<f64>()
        / idx.reports.len().max(1) as f64;
    eprintln!(
        "pivot table: {} pivots x {} buckets, metric {:?}, cap {}, select_k {}, {} bytes, build {:.0} ms, sampled window pairs pruned {:.1}%",
        idx.params().m,
        idx.num_buckets(),
        metric,
        cli.pivot_cap,
        select_k,
        idx.table_bytes(),
        idx.build_ms,
        100.0 * pruned
    );
    builder.candidate_source(idx.source());
    if cli.pivot_accept {
        builder.filter(idx.accept_filter().expect("TED metric"));
    }
    Ok(idx)
}
