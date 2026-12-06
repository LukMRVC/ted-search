use clap::{Parser, ValueEnum};
use colored::Colorize;
use std::{fmt::Display, path::PathBuf};
use ted_search::{
    create_algorithm, create_sed_algorithm, create_sed_exact_algorithm,
    create_sed_struct_algorithm, Algorithm, BinaryBranchFactory, LabelIntersectionFactory,
    StructuralFactory, TraversalKind,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum LowerBoundMethods {
    /// Label intersection lower bound
    Lblint,
    /// String edit distance lower bound
    Sed,
    /// Exact string edit distance lower bound
    SedExact,
    /// String edit distance with structure lower bound
    SEDStruct,
    /// Structural filter lower bound
    Structural,
    /// Binary branch lower bound
    Bib,
    /// No lower bound: only meaningful with --verify, verifies the whole size window
    None,
}

impl Display for LowerBoundMethods {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            LowerBoundMethods::Lblint => "Lblint",
            LowerBoundMethods::Sed => "Sed",
            LowerBoundMethods::SedExact => "SedExact",
            LowerBoundMethods::SEDStruct => "SEDStruct",
            LowerBoundMethods::Structural => "Structural",
            LowerBoundMethods::Bib => "Bib",
            LowerBoundMethods::None => "None",
        };
        write!(f, "{}", name)
    }
}

/// Probe set of the postings source.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum PostingProbes {
    /// k+1 query nodes with the shortest posting ranges, any satisfied probe qualifies
    #[value(name = "kplus1")]
    Kplus1,
    /// min(|Q|, 2k+2) probes, at least P-k satisfied
    #[value(name = "2k")]
    TwoK,
    /// all |Q| nodes, at least |Q|-k satisfied (full structural lower bound via the index)
    #[value(name = "all")]
    All,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum TraversalOption {
    Preorder,
    Postorder,
    ReversedPreorder,
    ReversedPostorder,
}

impl From<TraversalOption> for TraversalKind {
    fn from(value: TraversalOption) -> Self {
        match value {
            TraversalOption::Preorder => TraversalKind::Preorder,
            TraversalOption::Postorder => TraversalKind::Postorder,
            TraversalOption::ReversedPreorder => TraversalKind::ReversedPreorder,
            TraversalOption::ReversedPostorder => TraversalKind::ReversedPostorder,
        }
    }
}

/// Collection-level candidate source used by --verify.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, ValueEnum)]
pub enum CandidateSourceKind {
    /// Every tree of the size window
    #[default]
    Window,
    /// Pivot table (LAESA): triangle-inequality pruning, see docs/pivot-table.md
    Pivot,
    /// Segment (pigeonhole) index over preorder with structure-aware keys
    Segments,
    /// Label posting lists with structural vectors (lib/ted-idx-postings)
    Postings,
}

#[derive(Parser)]
#[command(name = "TED Search CLI")]
#[command(version = "0.1.0")]
#[command(about = "A command-line interface for TED search algorithms", long_about = None)]
pub struct Cli {
    /// Path to the dataset file
    #[arg(short, long)]
    pub dataset: PathBuf,

    /// Path to the queries file in CSV format <threshold>;<tree>
    #[arg(short, long)]
    pub queries: PathBuf,

    /// Run using this lower bound method
    #[arg(value_enum)]
    pub method: LowerBoundMethods,

    /// First traversal used by sed, sed-exact, and sed-struct
    #[arg(long = "sed-traversal-first", value_enum, default_value_t = TraversalOption::Preorder)]
    pub sed_traversal_first: TraversalOption,

    /// Second traversal used by sed, sed-exact, and sed-struct
    #[arg(long = "sed-traversal-second", value_enum, default_value_t = TraversalOption::Postorder)]
    pub sed_traversal_second: TraversalOption,

    /// Total number of runs for each method
    /// Then the lowest duration of all runs is taken as result
    #[arg(long = "runs", short = 'r', default_value_t = 1)]
    pub runs: usize,

    /// Path to the output candidates file
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Turns on formatted output, and off human readable
    #[arg(long = "formatted", short = 'f', default_value_t = false)]
    pub formatted: bool,

    /// End-to-end mode: size window -> lower-bound filter -> exact TED
    /// verification (single-threaded). Reports verified results instead of
    /// lower-bound candidates. With --output writes `<Method>_results.csv`
    /// (`query,tree` per line) instead of `<Method>_candidates.csv`.
    #[arg(long = "verify", default_value_t = false)]
    pub verify: bool,

    /// With --verify: write one CSV row of statistics per query to this file
    #[arg(long = "stats", requires = "verify")]
    pub stats: Option<PathBuf>,

    /// With --verify: build the verification index of all data trees up front
    /// instead of lazily per verified pair (faster, needs much more memory)
    #[arg(long = "prebuild-verify-index", requires = "verify")]
    pub prebuild_verify_index: bool,

    /// With --verify: accept results without exact TED when an edit mapping
    /// of cost <= k can be read off the sed-struct alignment (upper bound,
    /// docs/ub-accept.md). With method sed-struct the lower bound and the
    /// upper bound share one filter; with any other method an accept-only
    /// filter (using the --sed-traversal-* strings) is appended to the chain.
    #[arg(long = "ub-accept", requires = "verify")]
    pub ub_accept: bool,

    /// With --verify: exact verifier. `topdiff` = foundation TopDiff;
    /// `topdiff-ws` = same budgets with a reusable workspace; `topdiff-sed` =
    /// string-edit-distance error budgets (docs/topdiff-sed-budget.md).
    /// All give identical results.
    #[arg(long = "verifier", value_enum, default_value_t = VerifierOption::Topdiff, requires = "verify")]
    pub verifier: VerifierOption,

    /// With --verify: candidate source (collection-level pruning before the filters)
    #[arg(long = "source", value_enum, default_value_t = CandidateSourceKind::Window)]
    pub source: CandidateSourceKind,

    /// --source pivot: pivots per size bucket (bytes per tree in the table)
    #[arg(long = "pivots", default_value_t = 16)]
    pub pivots: usize,

    /// --source pivot: distance stored in the table
    #[arg(long = "pivot-metric", value_enum, default_value_t = crate::pivot::PivotMetricOpt::Sed)]
    pub pivot_metric: crate::pivot::PivotMetricOpt,

    /// --source pivot: cap C of stored distances (1..=255; a stored C means ">= C")
    #[arg(long = "pivot-cap", default_value_t = 255)]
    pub pivot_cap: u8,

    /// --source pivot: also accept pairs with d(Q,p) + d(T,p) <= k without TED (needs --pivot-metric ted)
    #[arg(long = "pivot-accept", default_value_t = false)]
    pub pivot_accept: bool,

    /// --source pivot: number of size buckets with their own pivots (1 = global pivots)
    #[arg(long = "pivot-buckets", default_value_t = 1)]
    pub pivot_buckets: usize,

    /// With --source segments: index levels 0..=L (2^(L+1)-1 postings per tree);
    /// queries with k >= 2^L get the whole window
    #[arg(long = "segment-max-level", default_value_t = 7)]
    pub segment_max_level: u32,

    /// With --source segments: second index over the mirrored trees
    /// (reversed postorder), candidates are intersected
    #[arg(long = "segment-mirror", default_value_t = false)]
    pub segment_mirror: bool,

    /// With --source segments: use up to this many levels above the minimal
    /// one (finer segments, more of them must match)
    #[arg(long = "segment-extra-levels", default_value_t = 0)]
    pub segment_extra_levels: u32,

    /// With --source segments: do not probe partitions with segments shorter
    /// than this; trees of such sizes are returned unfiltered
    #[arg(long = "segment-min-len", default_value_t = 1)]
    pub segment_min_len: usize,

    /// With --source segments: ablation, accept on one matching segment
    /// instead of 2^level - k
    #[arg(long = "segment-no-count-filter", default_value_t = false)]
    pub segment_no_count_filter: bool,

    /// With --source segments: ablation, skip the four-region payload test
    #[arg(long = "segment-no-payload-test", default_value_t = false)]
    pub segment_no_payload_test: bool,

    /// With --source postings: which query nodes are probed
    #[arg(long = "posting-probes", value_enum, default_value_t = PostingProbes::Kplus1)]
    pub posting_probes: PostingProbes,

    /// With --source postings: scan the posting lists of all probes instead of
    /// completing the count of the k+1-probe survivors by point lookups
    #[arg(long = "posting-scan")]
    pub posting_scan: bool,

    /// CSV query delimiter
    #[clap(long, default_value_t = ';')]
    pub delimiter: char,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum VerifierOption {
    Topdiff,
    TopdiffWs,
    TopdiffSed,
}

impl From<VerifierOption> for ted_search::Verifier {
    fn from(v: VerifierOption) -> Self {
        match v {
            VerifierOption::Topdiff => ted_search::Verifier::TopDiff,
            VerifierOption::TopdiffWs => ted_search::Verifier::TopDiffWs,
            VerifierOption::TopdiffSed => ted_search::Verifier::TopDiffSed,
        }
    }
}

impl Cli {
    /// The lower-bound algorithm, or `None` for the `none` method (no filter).
    pub fn algorithm(&self) -> Option<Algorithm> {
        let traversal_a: TraversalKind = self.sed_traversal_first.into();
        let traversal_b: TraversalKind = self.sed_traversal_second.into();

        match self.method {
            LowerBoundMethods::Sed | LowerBoundMethods::SedExact | LowerBoundMethods::SEDStruct
                if !self.formatted =>
            {
                println!(
                    "{} Using traversals: {} and {}",
                    "Info:".blue(),
                    format!("{:?}", traversal_a).blue(),
                    format!("{:?}", traversal_b).blue()
                );
                if traversal_a == traversal_b {
                    eprintln!(
                        "{}",
                        "Warning: Both traversals for SED-based algorithm are the same. Consider using different traversals for better performance.".yellow()
                    );
                }
            }
            _ => {}
        }

        Some(match self.method {
            LowerBoundMethods::None => return None,
            LowerBoundMethods::Lblint => create_algorithm::<LabelIntersectionFactory>(),
            LowerBoundMethods::Sed => create_sed_algorithm(traversal_a, traversal_b),
            LowerBoundMethods::SedExact => create_sed_exact_algorithm(traversal_a, traversal_b),
            LowerBoundMethods::SEDStruct => create_sed_struct_algorithm(traversal_a, traversal_b),
            LowerBoundMethods::Structural => create_algorithm::<StructuralFactory>(),
            LowerBoundMethods::Bib => create_algorithm::<BinaryBranchFactory>(),
        })
    }
}
