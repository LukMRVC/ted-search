//! Choice of the exact verifier (bounded TED implementation) used by the
//! [`SearchEngine`](crate::SearchEngine). All verifiers return the same
//! distances; they differ in how much work they do per pair.

use ted_verify::{ted_k_budget, ted_k_counted, BudgetConfig, TopDiffIndex, Workspace};

/// Which bounded-TED implementation verifies the pairs the filters pass on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Verifier {
    /// Foundation TopDiff (`ted_verify::ted_k`): node-count error budgets,
    /// matrices allocated per pair.
    #[default]
    TopDiff,
    /// Same budgets, but reusable workspace and `u16` cells
    /// (`ted_verify::ted_k_ws`).
    TopDiffWs,
    /// Budgets from postorder string edit distance tables for subtree pairs
    /// and for the single cells of the forest DP (`ted_verify::ted_k_sed`).
    /// See `docs/topdiff-sed-budget.md`.
    TopDiffSed,
}

impl Verifier {
    pub fn name(self) -> &'static str {
        match self {
            Verifier::TopDiff => "topdiff",
            Verifier::TopDiffWs => "topdiff-ws",
            Verifier::TopDiffSed => "topdiff-sed",
        }
    }
}

/// Deterministic work counters of the verification phase of one query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VerifyWork {
    /// Keyroot-pair subproblems (forest-distance DPs).
    pub subproblems: u64,
    /// Forest-distance DP cells.
    pub cells: u64,
    /// String DP cells of the budget tables (`topdiff-sed` only).
    pub sed_cells: u64,
}

/// Per-query verifier state (owns the reusable workspace).
pub(crate) struct VerifierState {
    kind: Verifier,
    ws: Workspace,
    foundation: VerifyWork,
}

impl VerifierState {
    pub(crate) fn new(kind: Verifier) -> Self {
        Self {
            kind,
            ws: Workspace::new(),
            foundation: VerifyWork::default(),
        }
    }

    #[inline]
    pub(crate) fn ted_k(&mut self, a: &TopDiffIndex, b: &TopDiffIndex, k: i32) -> i32 {
        match self.kind {
            Verifier::TopDiff => {
                let (d, subproblems, cells) = ted_k_counted(a, b, k);
                self.foundation.subproblems += subproblems;
                self.foundation.cells += cells;
                d
            }
            Verifier::TopDiffWs => ted_k_budget(&mut self.ws, a, b, k, BudgetConfig::TRIVIAL),
            Verifier::TopDiffSed => ted_k_budget(&mut self.ws, a, b, k, BudgetConfig::SED),
        }
    }

    pub(crate) fn work(&self) -> VerifyWork {
        match self.kind {
            Verifier::TopDiff => self.foundation,
            _ => VerifyWork {
                subproblems: self.ws.counters.subproblems,
                cells: self.ws.counters.fd_cells,
                sed_cells: self.ws.counters.sed_cells,
            },
        }
    }
}
