//! End-to-end threshold search: size window -> candidate source -> pair
//! filters -> exact verification.
//!
//! A [`SearchEngine`] is BUILT ONCE from a size-sorted collection (the order
//! produced by `parse_dataset`) and then answers any number of queries
//! `(tree, k)` with the ids of all collection trees whose tree edit distance
//! (unit costs) to the query is `<= k`.
//!
//! Per query the engine runs, single-threaded:
//!
//! 1. **window**: binary search for the trees with size in `[|Q|-k, |Q|+k]`
//!    (the only ones that can qualify, as TED >= ||T1|-|T2||);
//! 2. **candidate source** ([`CandidateSource`]): by default every tree in the
//!    window; index structures return a (sound) subset of it;
//! 3. **pair filters** ([`PairFilter`], chained in registration order): each
//!    pair is `Reject`ed, `Accept`ed without TED, or left to `Verify`;
//! 4. **verification**: bounded exact TED ([`ted_verify::ted_k`]) for every pair
//!    that survived all filters undecided.
//!
//! Index/preprocessing construction is NOT part of query time: do it before
//! calling [`SearchEngine::query`] and time it yourself (see
//! [`SearchEngine::build_time_ns`] for the engine-internal part).
//!
//! # Extension points
//!
//! * [`CandidateSource`]: *pre*-filter at collection level (pivot tables,
//!   segment indexes, label posting lists, ...).
//! * [`PairFilter`]: per-pair decision, may also prove membership.
//!
//! Both have a soundness contract that the engine cannot check for you; it is
//! stated on each trait. Registering them:
//!
//! ```ignore
//! let trees: Vec<ParsedTree> = parse_dataset(&path, &mut dict)?; // size-sorted
//! let mut b = SearchEngine::builder(&trees);
//! b.candidate_source(MyPostingListSource::build(&trees)); // optional, default = whole window
//! b.filter(LowerBoundFilter::new(StructuralAlgorithm::default(), &trees)?); // Reject / Verify
//! b.filter(MyUpperBoundFilter::build(&trees));            // may Accept
//! let engine = b.build()?;
//! let out = engine.query(0, &query_tree, 5);               // out.results, out.stats
//! ```

use std::cell::OnceCell;
use std::ops::Range;
use std::time::Instant;

use ted_base::LowerBoundMethod;
use ted_verify::TopDiffIndex;
use crate::verifier::{Verifier, VerifierState, VerifyWork};
use tree_parsing::ParsedTree;

/// Everything a [`CandidateSource`] / [`PairFilter`] may know about the query.
pub struct QueryCtx<'a> {
    /// Position of the query in the query file (for reporting only).
    pub id: usize,
    /// The parsed query tree.
    pub tree: &'a ParsedTree,
    /// Number of nodes of the query.
    pub size: usize,
    /// Distance threshold: a tree is a result iff `TED(query, tree) <= k`.
    pub k: usize,
    topdiff: OnceCell<TopDiffIndex>,
}

impl<'a> QueryCtx<'a> {
    pub fn new(id: usize, tree: &'a ParsedTree, k: usize) -> Self {
        Self {
            id,
            tree,
            size: tree.count(),
            k,
            topdiff: OnceCell::new(),
        }
    }

    /// Postorder index of the query used by the verifier. Built on first use
    /// (once per query) and shared with the verification step, so a filter that
    /// needs it does not cost an extra construction.
    pub fn topdiff(&self) -> &TopDiffIndex {
        self.topdiff.get_or_init(|| TopDiffIndex::from_tree(self.tree))
    }
}

/// Source of candidate tree ids for a query (collection-level pruning).
///
/// # Soundness contract
///
/// `candidates` must push into `out` (which the engine has cleared) ids that
/// are
///
/// * inside `window` (positions in the size-sorted collection whose size is in
///   `[|Q|-k, |Q|+k]`; the engine already computed it),
/// * free of duplicates, and
/// * a SUPERSET of every tree in `window` whose TED to the query is `<= k`.
///
/// I.e. no false negatives. False positives are fine, they are removed later
/// by filters and verification. Ascending id order is recommended but not
/// required. The source is built once (outside the engine) and then queried
/// through `&self`; keep per-query scratch space local to the call.
pub trait CandidateSource {
    /// Short name for reports.
    fn name(&self) -> &str;

    /// Append the candidate ids for `query` to `out`.
    fn candidates(&self, query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>);
}

/// Default source: every tree of the size window.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowSource;

impl CandidateSource for WindowSource {
    fn name(&self) -> &str {
        "window"
    }

    fn candidates(&self, _query: &QueryCtx, window: Range<usize>, out: &mut Vec<u32>) {
        out.extend(window.start as u32..window.end as u32);
    }
}

/// Verdict of a [`PairFilter`] for one `(query, tree)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// TED(query, tree) > k is certain. The pair is dropped.
    Reject,
    /// TED(query, tree) <= k is certain. The pair is a result; TED is NOT run.
    Accept,
    /// Undecided: ask the next filter, and finally the exact verifier.
    Verify,
}

/// Pair-level filter, chained in registration order: the first filter that
/// answers `Reject` or `Accept` decides the pair and later filters are not
/// asked; `Verify` passes the pair on; pairs that every filter passes on are
/// verified with exact bounded TED.
///
/// # Soundness contract
///
/// * `Reject` only if TED(query, tree) > k is certain (a lower bound > k).
///   Wrongly rejecting loses a true result (false negative).
/// * `Accept` only if TED(query, tree) <= k is certain (an upper bound <= k).
///   Wrongly accepting adds a wrong result (false positive that no later stage
///   corrects).
/// * When unsure, answer `Verify`. A filter that always answers `Verify` is
///   always correct.
///
/// A filter is built once from the collection (preprocessing lives in its
/// constructor, outside query time). For each query the engine calls
/// [`prepare`](PairFilter::prepare) once, which returns the per-query state
/// ([`QueryFilter`]); this is where the query is preprocessed and scratch
/// buffers live.
pub trait PairFilter {
    /// Short name for reports.
    fn name(&self) -> &str;

    /// Create the per-query decision state. `query.k` is the threshold.
    fn prepare<'s>(&'s self, query: &QueryCtx) -> Box<dyn QueryFilter + 's>;
}

/// Per-query half of a [`PairFilter`].
pub trait QueryFilter {
    /// Decide for the collection tree at position `tree_id` (an index into the
    /// slice the engine was built from). Subject to the contract on
    /// [`PairFilter`].
    fn decide(&mut self, query: &QueryCtx, tree_id: u32) -> Decision;
}

/// Adapter: any existing [`LowerBoundMethod`] as a [`PairFilter`]. A pair is
/// `Reject`ed iff `lower_bound > k * T::DIVISOR` (same test as the legacy
/// `Algorithm::search`), else `Verify`. It never answers `Accept`.
pub struct LowerBoundFilter<T: LowerBoundMethod> {
    algo: T,
    data: Vec<T::PreprocessedDataType>,
}

impl<T: LowerBoundMethod> LowerBoundFilter<T> {
    /// Preprocesses the whole collection (do this at build time).
    pub fn new(algo: T, trees: &[ParsedTree]) -> Result<Self, String> {
        let data = algo.preprocess(trees)?;
        Ok(Self { algo, data })
    }
}

struct LowerBoundQuery<'s, T: LowerBoundMethod> {
    filter: &'s LowerBoundFilter<T>,
    query: T::PreprocessedDataType,
}

impl<T: LowerBoundMethod> PairFilter for LowerBoundFilter<T> {
    fn name(&self) -> &str {
        T::NAME
    }

    fn prepare<'s>(&'s self, query: &QueryCtx) -> Box<dyn QueryFilter + 's> {
        let mut pq = self
            .algo
            .preprocess(std::slice::from_ref(query.tree))
            .expect("Unable to preprocess query");
        Box::new(LowerBoundQuery {
            filter: self,
            query: pq.remove(0),
        })
    }
}

impl<T: LowerBoundMethod> QueryFilter for LowerBoundQuery<'_, T> {
    #[inline]
    fn decide(&mut self, query: &QueryCtx, tree_id: u32) -> Decision {
        let lb = self.filter.algo.lower_bound(
            &self.query,
            &self.filter.data[tree_id as usize],
            query.k,
        );
        if lb <= query.k * T::DIVISOR {
            Decision::Verify
        } else {
            Decision::Reject
        }
    }
}

/// Per-query counters and timings. All times are wall-clock nanoseconds of the
/// query only (no index construction).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryStats {
    pub query_id: usize,
    pub k: usize,
    pub query_size: usize,
    /// Trees in the size window `[|Q|-k, |Q|+k]`.
    pub window: usize,
    /// Ids returned by the candidate source.
    pub candidates: usize,
    /// Pairs dropped by a filter (`Reject`).
    pub rejected: usize,
    /// Pairs accepted by a filter without TED (`Accept`).
    pub accepted: usize,
    /// Pairs on which exact TED was run.
    pub verified: usize,
    /// Result size (`accepted` + verified pairs with TED <= k).
    pub results: usize,
    pub candidates_ns: u64,
    pub filter_ns: u64,
    pub verify_ns: u64,
    /// Whole query, including window computation and result sorting.
    pub total_ns: u64,
    /// Deterministic work of the verification phase (see [`VerifyWork`]).
    pub verify_work: VerifyWork,
}

/// Answer of one query.
#[derive(Debug, Clone, Default)]
pub struct QueryOutput {
    /// Ids (positions in the collection), ascending.
    pub results: Vec<u32>,
    pub stats: QueryStats,
}

pub struct SearchEngineBuilder<'a> {
    trees: &'a [ParsedTree],
    source: Option<Box<dyn CandidateSource + 'a>>,
    filters: Vec<Box<dyn PairFilter + 'a>>,
    prebuild_verify_index: bool,
    verifier: Verifier,
}

impl<'a> SearchEngineBuilder<'a> {
    /// Choose the exact verifier (default: [`Verifier::TopDiff`]). All
    /// verifiers give identical results.
    pub fn verifier(&mut self, v: Verifier) -> &mut Self {
        self.verifier = v;
        self
    }

    /// The collection the engine is being built for (for building sources/filters).
    pub fn trees(&self) -> &'a [ParsedTree] {
        self.trees
    }

    /// Replace the default [`WindowSource`].
    pub fn candidate_source(&mut self, s: impl CandidateSource + 'a) -> &mut Self {
        self.source = Some(Box::new(s));
        self
    }

    pub fn candidate_source_boxed(&mut self, s: Box<dyn CandidateSource + 'a>) -> &mut Self {
        self.source = Some(s);
        self
    }

    /// Append a filter to the chain (runs after the previously added ones).
    pub fn filter(&mut self, f: impl PairFilter + 'a) -> &mut Self {
        self.filters.push(Box::new(f));
        self
    }

    pub fn filter_boxed(&mut self, f: Box<dyn PairFilter + 'a>) -> &mut Self {
        self.filters.push(f);
        self
    }

    /// Build the data-side verification index of ALL trees now instead of
    /// lazily per verified pair. Faster when many pairs get verified, but costs
    /// several bytes*nodes*~28 of memory (GBs for swissprot). Default: off.
    pub fn prebuild_verify_index(&mut self, yes: bool) -> &mut Self {
        self.prebuild_verify_index = yes;
        self
    }

    /// Fails if the collection is not sorted by node count (non-decreasing).
    pub fn build(&mut self) -> Result<SearchEngine<'a>, String> {
        let start = Instant::now();
        if self.trees.len() > u32::MAX as usize {
            return Err("collection too large for u32 ids".into());
        }
        let sizes: Vec<u32> = self.trees.iter().map(|t| t.count() as u32).collect();
        if sizes.windows(2).any(|w| w[0] > w[1]) {
            return Err("collection must be sorted by tree size (use parse_dataset)".into());
        }
        let verify_index = self
            .prebuild_verify_index
            .then(|| self.trees.iter().map(TopDiffIndex::from_tree).collect());
        Ok(SearchEngine {
            trees: self.trees,
            sizes,
            source: self.source.take().unwrap_or_else(|| Box::new(WindowSource)),
            filters: std::mem::take(&mut self.filters),
            verify_index,
            verifier: self.verifier,
            build_time_ns: start.elapsed().as_nanos() as u64,
        })
    }
}

/// Built-once search engine. See the [module docs](self).
pub struct SearchEngine<'a> {
    trees: &'a [ParsedTree],
    sizes: Vec<u32>,
    source: Box<dyn CandidateSource + 'a>,
    filters: Vec<Box<dyn PairFilter + 'a>>,
    verify_index: Option<Vec<TopDiffIndex>>,
    verifier: Verifier,
    build_time_ns: u64,
}

impl<'a> SearchEngine<'a> {
    /// Start building an engine over a size-sorted collection.
    pub fn builder(trees: &'a [ParsedTree]) -> SearchEngineBuilder<'a> {
        SearchEngineBuilder {
            trees,
            source: None,
            filters: Vec::new(),
            prebuild_verify_index: false,
            verifier: Verifier::default(),
        }
    }

    /// Time spent inside [`SearchEngineBuilder::build`] (sizes, optional
    /// prebuilt verification index). Source/filter construction happens in
    /// their own constructors and is not included.
    pub fn build_time_ns(&self) -> u64 {
        self.build_time_ns
    }

    pub fn len(&self) -> usize {
        self.trees.len()
    }

    pub fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }

    /// Names of the source and the filter chain, for reports.
    pub fn describe(&self) -> String {
        let mut s = self.source.name().to_string();
        for f in &self.filters {
            s.push('>');
            s.push_str(f.name());
        }
        s
    }

    /// Positions `[lo, hi)` of the trees with size in `[q_size-k, q_size+k]`.
    pub fn size_window(&self, q_size: usize, k: usize) -> Range<usize> {
        let lo_size = q_size.saturating_sub(k);
        let hi_size = q_size.saturating_add(k);
        let lo = self.sizes.partition_point(|&s| (s as usize) < lo_size);
        let hi = self.sizes.partition_point(|&s| (s as usize) <= hi_size);
        lo..hi.max(lo)
    }

    /// All trees with `TED(query, tree) <= k`.
    pub fn query(&self, query_id: usize, query: &ParsedTree, k: usize) -> QueryOutput {
        let total = Instant::now();
        let ctx = QueryCtx::new(query_id, query, k);
        let window = self.size_window(ctx.size, k);
        let mut stats = QueryStats {
            query_id,
            k,
            query_size: ctx.size,
            window: window.len(),
            ..Default::default()
        };

        // 1. candidates
        let t = Instant::now();
        let mut cands: Vec<u32> = Vec::new();
        self.source.candidates(&ctx, window.clone(), &mut cands);
        stats.candidates = cands.len();
        stats.candidates_ns = t.elapsed().as_nanos() as u64;
        debug_assert!(
            cands.iter().all(|&c| window.contains(&(c as usize))),
            "CandidateSource {} returned ids outside the window",
            self.source.name()
        );

        // 2. filter chain
        let t = Instant::now();
        let mut results: Vec<u32> = Vec::new();
        let mut to_verify: Vec<u32> = Vec::new();
        {
            let mut chain: Vec<Box<dyn QueryFilter + '_>> =
                self.filters.iter().map(|f| f.prepare(&ctx)).collect();
            'pairs: for &id in &cands {
                for f in chain.iter_mut() {
                    match f.decide(&ctx, id) {
                        Decision::Reject => {
                            stats.rejected += 1;
                            continue 'pairs;
                        }
                        Decision::Accept => {
                            stats.accepted += 1;
                            results.push(id);
                            continue 'pairs;
                        }
                        Decision::Verify => {}
                    }
                }
                to_verify.push(id);
            }
        }
        stats.filter_ns = t.elapsed().as_nanos() as u64;

        // 3. exact verification
        let t = Instant::now();
        if !to_verify.is_empty() {
            let kk = k.min(i32::MAX as usize / 4) as i32;
            let q_idx = ctx.topdiff();
            let mut verifier = VerifierState::new(self.verifier);
            for &id in &to_verify {
                let d = match &self.verify_index {
                    Some(all) => verifier.ted_k(q_idx, &all[id as usize], kk),
                    None => verifier.ted_k(q_idx, &TopDiffIndex::from_tree(&self.trees[id as usize]), kk),
                };
                if d <= kk {
                    results.push(id);
                }
            }
            stats.verify_work = verifier.work();
        }
        stats.verified = to_verify.len();
        stats.verify_ns = t.elapsed().as_nanos() as u64;

        results.sort_unstable();
        stats.results = results.len();
        stats.total_ns = total.elapsed().as_nanos() as u64;
        QueryOutput { results, stats }
    }
}
