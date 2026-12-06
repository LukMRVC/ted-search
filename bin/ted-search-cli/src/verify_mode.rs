//! End-to-end mode (`--verify`): size window -> lower-bound filter -> exact TED.

use std::{
    fs::File,
    io::{BufWriter, Write},
    process::ExitCode,
    time::Instant,
};

use colored::Colorize;
use ted_search::{Algorithm, ParsedTree, QueryOutput, SearchEngine};

use crate::cli::{CandidateSourceKind, Cli, PostingProbes};
use ted_idx_postings::{ProbeMode, SharedPostings};

fn us(ns: u64) -> f64 {
    ns as f64 / 1000.0
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1_000_000.0
}

pub fn run(
    cli: &Cli,
    algorithm: Option<Algorithm>,
    data: &[ParsedTree],
    queries: &[(usize, ParsedTree)],
) -> ExitCode {
    // ---- build (never part of query time) ----
    let build_start = Instant::now();
    let mut builder = SearchEngine::builder(data);
    if cli.source == crate::cli::CandidateSourceKind::Pivot {
        if let Err(e) = crate::pivot::register(cli, data, queries, &mut builder) {
            eprintln!("{}", format!("Pivot table: {e}").red());
            return ExitCode::FAILURE;
        }
    }
    // --ub-accept (docs/ub-accept.md): for sed-struct one combined filter
    // (reject by lower bound, accept by upper bound, shared index) replaces
    // the plain lower-bound filter; otherwise the method's own filter is
    // registered here and an accept-only filter is appended after it.
    let mut algorithm = algorithm;
    if cli.ub_accept {
        let combined = cli.method == crate::cli::LowerBoundMethods::SEDStruct;
        let own = algorithm.take().filter(|_| !combined).map(|a| a.into_filter(data));
        let ub = ted_search::SedStructUbFilter::new(
            cli.sed_traversal_first.into(),
            cli.sed_traversal_second.into(),
            data,
            combined,
        );
        match (own.transpose(), ub) {
            (Ok(own), Ok(ub)) => {
                if let Some(f) = own {
                    builder.filter_boxed(f);
                }
                builder.filter(ub);
            }
            (Err(e), _) | (_, Err(e)) => {
                eprintln!("{}", format!("Filter preprocessing failed: {e}").red());
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(algo) = algorithm {
        match algo.into_filter(data) {
            Ok(f) => {
                builder.filter_boxed(f);
            }
            Err(e) => {
                eprintln!("{}", format!("Filter preprocessing failed: {e}").red());
                return ExitCode::FAILURE;
            }
        }
    }
    // candidate source (--source segments): built here, outside query time
    let mut segments = None;
    if cli.source == crate::cli::CandidateSourceKind::Segments {
        let src = ted_idx_segments::SegmentSource::build(
            data,
            ted_idx_segments::SegmentConfig {
                max_level: cli.segment_max_level.min(ted_idx_segments::MAX_LEVEL_LIMIT),
                mirror: cli.segment_mirror,
                count_filter: !cli.segment_no_count_filter,
                payload_test: !cli.segment_no_payload_test,
                extra_levels: cli.segment_extra_levels,
                min_seg_len: cli.segment_min_len.max(1),
                ..Default::default()
            },
        );
        segments = Some((src.info(), src.stats()));
        builder.candidate_source(src);
    }
    let mut postings: Option<SharedPostings> = None;
    if cli.source == CandidateSourceKind::Postings {
        let mode = match cli.posting_probes {
            PostingProbes::Kplus1 => ProbeMode::KPlus1,
            PostingProbes::TwoK => ProbeMode::TwoK,
            PostingProbes::All => ProbeMode::All,
        };
        let mut src = ted_idx_postings::PostingsSource::build(data, mode);
        src.set_scan_all(cli.posting_scan);
        let src = SharedPostings(std::sync::Arc::new(src));
        let st = src.0.index_stats();
        println!(
            "Postings index: {} labels, {} entries, {:.1} MB in memory, ~{:.1} MB paged estimate, built in {:.1} ms",
            st.labels,
            st.entries,
            st.memory_bytes as f64 / 1e6,
            st.page_bytes_estimate as f64 / 1e6,
            ms(st.build_ns)
        );
        postings = Some(src.clone());
        builder.candidate_source(src);
    }
    builder.prebuild_verify_index(cli.prebuild_verify_index);
    let verifier: ted_search::Verifier = cli.verifier.into();
    builder.verifier(verifier);
    let engine = match builder.build() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}", format!("Engine build failed: {e}").red());
            return ExitCode::FAILURE;
        }
    };
    let build_ns = build_start.elapsed().as_nanos() as u64;

    // ---- queries; with --runs N keep the fastest complete run ----
    let mut best: Option<(u64, Vec<QueryOutput>)> = None;
    for _ in 0..cli.runs.max(1) {
        let outs: Vec<QueryOutput> = queries
            .iter()
            .enumerate()
            .map(|(i, (k, tree))| engine.query(i, tree, *k))
            .collect();
        let total: u64 = outs.iter().map(|o| o.stats.total_ns).sum();
        if best.as_ref().is_none_or(|(t, _)| total < *t) {
            best = Some((total, outs));
        }
    }
    let (_, outs) = best.expect("at least one run");

    // ---- summary ----
    let sum = |f: fn(&ted_search::QueryStats) -> u64| outs.iter().map(|o| f(&o.stats)).sum::<u64>();
    let n = outs.len().max(1) as f64;
    let total_ns = sum(|s| s.total_ns);
    let cand_ns = sum(|s| s.candidates_ns);
    let filt_ns = sum(|s| s.filter_ns);
    let ver_ns = sum(|s| s.verify_ns);
    let cnt = |f: fn(&ted_search::QueryStats) -> usize| outs.iter().map(|o| f(&o.stats)).sum::<usize>();
    let (window, cands, rejected, accepted, verified, results) = (
        cnt(|s| s.window),
        cnt(|s| s.candidates),
        cnt(|s| s.rejected),
        cnt(|s| s.accepted),
        cnt(|s| s.verified),
        cnt(|s| s.results),
    );

    // verifier work counters (deterministic; see docs/topdiff-sed-budget.md)
    {
        let w = |f: fn(&ted_search::VerifyWork) -> u64| outs.iter().map(|o| f(&o.stats.verify_work)).sum::<u64>();
        println!(
            "verifier:{} verify_subproblems:{} verify_cells:{} verify_sed_cells:{}",
            verifier.name(),
            w(|v| v.subproblems),
            w(|v| v.cells),
            w(|v| v.sed_cells)
        );
    }

    if cli.formatted {
        println!("{}", cli.method);
        println!("time:{}ms", (total_ns / 1_000_000));
        println!("results:{results}");
        println!("verified:{verified}");
        println!("build:{}ms", build_ns / 1_000_000);
    } else {
        println!("{} {}", "Pipeline:".blue(), engine.describe());
        println!("Build time (not in query time): {:.1} ms", ms(build_ns));
        println!(
            "Queries: {}  total {:.1} ms  avg {:.3} ms/query",
            outs.len(),
            ms(total_ns),
            ms(total_ns) / n
        );
        println!(
            "  split: candidates {:.1} ms, filter {:.1} ms, verify {:.1} ms",
            ms(cand_ns),
            ms(filt_ns),
            ms(ver_ns)
        );
        println!(
            "Counters: window {window}, candidates {cands}, rejected {rejected}, accepted {accepted}, verified {verified}, results {results}"
        );
    }

    // ---- segment index report (--source segments) ----
    if let Some((info, stats)) = &segments {
        let st = stats.snapshot();
        let runs = cli.runs.max(1) as u64;
        println!(
            "segments-index: trees {} max_level {} mirror {} entries {} groups {} bytes {} build_ms {:.1}",
            info.trees, info.max_level, info.mirror, info.entries, info.groups, info.bytes, info.build_ms
        );
        println!(
            "segments-query: queries {} window {} candidates {} fallback_small {} fallback_short {} fallback_level {} fallback_level_queries {} probes {} scanned {} hash_hits {} payload_hits {} cand_ms {:.1}",
            st.queries / runs,
            st.window / runs,
            st.candidates / runs,
            st.fallback_small / runs,
            st.fallback_short / runs,
            st.fallback_level / runs,
            st.fallback_level_queries / runs,
            st.probes / runs,
            st.scanned / runs,
            st.hash_hits / runs,
            st.payload_hits / runs,
            ms(cand_ns)
        );
    }
    if let Some(p) = &postings {
        // counters cover all --runs passes
        let t = p.0.totals();
        let q = t.queries.max(1) as f64;
        println!(
            "Postings: fallback queries {}/{}, entries scanned/query {:.0}, vector tests/query {:.0}, lookups/query {:.0}",
            t.fallbacks,
            t.queries,
            t.scanned as f64 / q,
            t.tests as f64 / q,
            t.lookups as f64 / q
        );
    }

    // ---- per-query statistics ----
    if let Some(path) = &cli.stats {
        let write = || -> std::io::Result<()> {
            let mut w = BufWriter::new(File::create(path)?);
            writeln!(
                w,
                "dataset,method,query,k,query_size,window,candidates,rejected,accepted,verified,results,cand_us,filter_us,verify_us,total_us"
            )?;
            for o in &outs {
                let s = &o.stats;
                writeln!(
                    w,
                    "{},{},{},{},{},{},{},{},{},{},{},{:.1},{:.1},{:.1},{:.1}",
                    cli.dataset.display(),
                    cli.method,
                    s.query_id,
                    s.k,
                    s.query_size,
                    s.window,
                    s.candidates,
                    s.rejected,
                    s.accepted,
                    s.verified,
                    s.results,
                    us(s.candidates_ns),
                    us(s.filter_ns),
                    us(s.verify_ns),
                    us(s.total_ns)
                )?;
            }
            w.flush()
        };
        if let Err(e) = write() {
            eprintln!("{}", format!("Failed to write stats {}: {e}", path.display()).red());
            return ExitCode::FAILURE;
        }
    }

    // ---- result ids ----
    if let Some(dir) = &cli.output {
        if !dir.is_dir() {
            eprintln!(
                "{}",
                format!("Output path is not a directory: {}", dir.display()).red()
            );
            return ExitCode::FAILURE;
        }
        let file = dir.join(format!("{}_results.csv", cli.method));
        let write = || -> std::io::Result<()> {
            let mut w = BufWriter::new(File::create(&file)?);
            for (qi, o) in outs.iter().enumerate() {
                for id in &o.results {
                    writeln!(w, "{qi},{id}")?;
                }
            }
            w.flush()
        };
        if let Err(e) = write() {
            eprintln!("{}", format!("Failed to write {}: {e}", file.display()).red());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
