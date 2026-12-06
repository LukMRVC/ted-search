//! `--ub-accept`: pair filter that ACCEPTS results without exact TED, using
//! the upper bound of [`ted_ub_sed`] (an edit mapping extracted from the
//! `sed-struct` alignment). See `docs/ub-accept.md`.

use ted_base::{LowerBoundMethod, TraversalKind, TraversalSelection};
use ted_lb_sed_struct::{StringStructAlgorithm, StringStructEDIndex};
use ted_ub_sed::{upper_bound, TreeRanks, UbScratch, UbStrategy};
use tree_parsing::ParsedTree;

use crate::engine::{Decision, PairFilter, QueryCtx, QueryFilter};

/// `sed-struct` lower bound and alignment-based upper bound over ONE shared
/// preprocessed collection (the traversal strings of the lower bound; the
/// upper bound stores nothing else).
///
/// Per pair: the lower bound is computed first (the unchanged two-row DP).
/// If it exceeds `k` the pair is `Reject`ed (or, with `lb_reject = false`,
/// passed on as `Verify`). Otherwise the frontier-recording DP is run, its
/// alignment is turned into an edit mapping, and the pair is `Accept`ed iff
/// the mapping costs `<= k`; else `Verify`.
///
/// Soundness: `Reject` is the `sed-struct` lower-bound test; `Accept` is
/// backed by an explicit edit mapping of cost `<= k`, which proves
/// `TED <= k`.
pub struct SedStructUbFilter {
    algo: StringStructAlgorithm,
    sel: TraversalSelection,
    data: Vec<StringStructEDIndex>,
    lb_reject: bool,
    strategy: UbStrategy,
}

impl SedStructUbFilter {
    /// Preprocesses the collection (build time). `lb_reject = true` makes the
    /// filter a drop-in replacement for the `sed-struct` lower-bound filter
    /// that additionally accepts; `false` gives an accept-only filter to put
    /// after any other filter.
    pub fn new(
        first: TraversalKind,
        second: TraversalKind,
        trees: &[ParsedTree],
        lb_reject: bool,
    ) -> Result<Self, String> {
        let algo = StringStructAlgorithm::new(first, second);
        let data = algo.preprocess(trees)?;
        Ok(Self {
            algo,
            sel: TraversalSelection { first, second },
            data,
            lb_reject,
            strategy: UbStrategy::default(),
        })
    }

    /// Replace the default [`UbStrategy`].
    pub fn with_strategy(mut self, strategy: UbStrategy) -> Self {
        self.strategy = strategy;
        self
    }
}

struct SedStructUbQuery<'s> {
    filter: &'s SedStructUbFilter,
    query: StringStructEDIndex,
    query_ranks: TreeRanks,
    tree_ranks: TreeRanks,
    scratch: UbScratch,
}

impl PairFilter for SedStructUbFilter {
    fn name(&self) -> &str {
        if self.lb_reject {
            "SED-STRUCT+UB"
        } else {
            "UB-ACCEPT"
        }
    }

    fn prepare<'s>(&'s self, query: &QueryCtx) -> Box<dyn QueryFilter + 's> {
        let q = self
            .algo
            .preprocess(std::slice::from_ref(query.tree))
            .expect("Unable to preprocess query")
            .remove(0);
        let mut query_ranks = TreeRanks::default();
        query_ranks.compute(self.sel, &q);
        Box::new(SedStructUbQuery {
            filter: self,
            query: q,
            query_ranks,
            tree_ranks: TreeRanks::default(),
            scratch: UbScratch::default(),
        })
    }
}

impl QueryFilter for SedStructUbQuery<'_> {
    fn decide(&mut self, query: &QueryCtx, tree_id: u32) -> Decision {
        let f = self.filter;
        let t = &f.data[tree_id as usize];
        let k = query.k;
        let lb = f.algo.lower_bound(&self.query, t, k);
        if lb > k {
            return if f.lb_reject {
                Decision::Reject
            } else {
                Decision::Verify
            };
        }
        self.tree_ranks.compute(f.sel, t);
        let r = upper_bound(
            &self.query,
            &mut self.query_ranks,
            t,
            &mut self.tree_ranks,
            f.sel,
            k,
            lb,
            f.strategy,
            &mut self.scratch,
        );
        if r.ub <= k {
            Decision::Accept
        } else {
            Decision::Verify
        }
    }
}
