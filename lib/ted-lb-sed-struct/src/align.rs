//! Frontier-recording variant of
//! [`bounded_string_edit_distance_with_structure`](crate::bounded_string_edit_distance_with_structure)
//! with a traceback.
//!
//! The lower-bound DP keeps only two rows of the Berghel-Roach / Ukkonen
//! frontier (`f[p][d]` = furthest row of `s1` reachable on diagonal `d` with
//! `p` edits). [`frontier_distance`] runs the very same recurrence (same band,
//! same budget pruning, same "no substitution when the structural test failed"
//! rule, same result) but keeps the row of every edit level, at most
//! `(k + 2) * (2k + 3)` cells. [`traceback`] then walks the recorded frontier
//! from the end cell back to the origin and emits the aligned position pairs
//! (matches and substitutions) of one optimal alignment, so the lower bound
//! and an alignment come out of a single pass.
//!
//! The alignment is what `ted-ub-sed` turns into a tree edit mapping (an upper
//! bound of TED). Nothing here is soundness critical for that use: whatever
//! pairs come out are re-validated there.

use crate::TraversalCharacter;

/// Reusable buffers of [`frontier_distance`] / [`traceback`].
#[derive(Debug, Default, Clone)]
pub struct FrontierScratch {
    /// `(threshold + 2)` rows of `width` cells; row `p + 1` is edit level `p`,
    /// row 0 is the all-`(-1, true)` "level -1".
    cells: Vec<(i32, bool)>,
    width: usize,
    zero: i32,
    k: i32,
    size_diff: i32,
    /// Distance found by the last run, if any.
    dist: Option<usize>,
}

impl FrontierScratch {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn at(&self, level: i32, diag: i32) -> (i32, bool) {
        self.cells[(level + 1) as usize * self.width + (self.zero + diag) as usize]
    }

    /// First diagonal computed at edit level `p` (mirrors the DP).
    #[inline]
    fn start_of(&self, p: i32) -> i32 {
        let budget = self.k - p;
        let min_valid = if budget <= 0 {
            self.size_diff
        } else {
            self.size_diff - budget
        };
        (-p).max(min_valid)
    }

    /// The three predecessor values the DP used for cell `(p, d)`:
    /// `(prev, cur, cur_may_substitute, next, cur_is_boundary)`.
    #[inline]
    fn preds(&self, p: i32, d: i32) -> (i32, i32, bool, i32, bool) {
        let next = self.at(p - 1, d + 1).0;
        if self.start_of(p) == -p {
            if d == -p {
                return (-1, p - 1, true, next, true);
            }
            if d == -p + 1 {
                let (cur, flag) = self.at(p - 1, d);
                return (p - 1, cur, flag, next, false);
            }
        }
        let (cur, flag) = self.at(p - 1, d);
        (self.at(p - 1, d - 1).0, cur, flag, next, false)
    }
}

/// Same value as
/// [`bounded_string_edit_distance_with_structure`](crate::bounded_string_edit_distance_with_structure)
/// (`usize::MAX` if the distance exceeds `min(k, |s2|)`), additionally leaving
/// the whole frontier in `scratch` for [`traceback`].
///
/// Requires `s1.len() <= s2.len()`. If the lengths differ by more than `k`
/// (a case the two-row DP does not support) the answer is `usize::MAX`.
pub fn frontier_distance(
    s1: &[TraversalCharacter],
    s2: &[TraversalCharacter],
    k: usize,
    scratch: &mut FrontierScratch,
) -> usize {
    use std::cmp::{max, min};
    debug_assert!(s1.len() <= s2.len());
    let s1len = s1.len() as i32;
    let s2len = s2.len() as i32;
    let size_diff = s2len - s1len;
    let k = min(k, i32::MAX as usize / 4) as i32;
    let threshold = min(s2len, k);
    let zero = threshold + 1;
    let width = (2 * threshold + 3) as usize;

    scratch.width = width;
    scratch.zero = zero;
    scratch.k = k;
    scratch.size_diff = size_diff;
    scratch.dist = None;
    scratch.cells.clear();
    if size_diff > threshold {
        // The two-row DP must not be called like this (its unchecked target
        // read would be out of bounds); the length difference alone decides.
        return usize::MAX;
    }
    scratch.cells.resize(width, (-1, true));

    let target_idx = (size_diff + zero) as usize;

    for p in 0..=threshold {
        // append the row of level p; the row of level p-1 is the one before it
        let base = (p as usize + 1) * width;
        scratch.cells.resize(base + width, (-1, true));
        let (before, row) = scratch.cells.split_at_mut(base);
        let prev_row = &before[base - width..];

        let budget = k - p;
        let (min_valid, max_valid) = if budget <= 0 {
            (size_diff, size_diff)
        } else {
            (size_diff - budget, size_diff + budget)
        };
        let start = max(-p, min_valid);
        let end = min(p + 1, max_valid + 1);

        // rolling predecessor values, exactly as in the two-row DP
        let mut current_cell: i32;
        let mut next_cell: i32;
        let mut next_flag: bool;
        if start == -p {
            current_cell = -1;
            next_cell = p - 1;
            next_flag = true;
        } else {
            let si = (zero + start) as usize;
            current_cell = prev_row[si - 1].0;
            (next_cell, next_flag) = prev_row[si];
        }

        let mut idx = (zero + start) as usize;
        for d in start..end {
            let previous_cell = current_cell;
            current_cell = next_cell;
            let can_substitute = next_flag;
            (next_cell, next_flag) = prev_row[idx + 1];

            let mut r = max(
                current_cell + i32::from(can_substitute),
                max(previous_cell, next_cell + 1),
            );
            if !can_substitute && r == current_cell {
                row[idx] = (r, false);
                idx += 1;
                continue;
            }
            let mut struct_ok = false;
            while r < s1len && r + d < s2len {
                let c1 = &s1[r as usize];
                let c2 = &s2[(r + d) as usize];
                struct_ok = p + (c1.sum - c2.sum).abs() <= k && p + (c1.diff - c2.diff).abs() <= k;
                if c1.char != c2.char || !struct_ok {
                    break;
                }
                r += 1;
            }
            row[idx] = (r, struct_ok);
            idx += 1;
        }

        if row[target_idx].0 >= s1len {
            scratch.dist = Some(p as usize);
            return p as usize;
        }
    }
    usize::MAX
}

/// Aligned pairs `(i, j)` (`s1[i]` with `s2[j]`; equal labels = match,
/// different labels = substitution) of one optimal alignment found by the last
/// successful [`frontier_distance`] run on the same `s1`, `s2`. The pairs are
/// appended to `out` in ascending order of both `i` and `j`. Does nothing if
/// the last run did not finish within its threshold.
///
/// Ties between predecessors are broken in favour of a substitution (it adds a
/// pair), then deletion, then insertion.
pub fn traceback(
    s1: &[TraversalCharacter],
    s2: &[TraversalCharacter],
    scratch: &FrontierScratch,
    out: &mut Vec<(u32, u32)>,
) {
    let Some(dist) = scratch.dist else { return };
    let (m, n) = (s1.len() as i32, s2.len() as i32);
    let first = out.len();
    let mut p = dist as i32;
    let mut d = scratch.size_diff;
    loop {
        let r = scratch.at(p, d).0;
        let (prev, cur, flag, next, boundary) = scratch.preds(p, d);
        let r0 = (cur + i32::from(flag)).max(prev).max(next + 1);
        // the slide: matched symbols on diagonal d
        let mut row = r.min(m).min(n - d);
        while row > r0.max(0).max(-d) {
            row -= 1;
            out.push((row as u32, (row + d) as u32));
        }
        if p == 0 {
            break;
        }
        if flag && cur + 1 == r0 {
            // substitution of (cur, cur + d); from the boundary it is the
            // initial run of deletions/insertions and nothing is paired
            if boundary || cur < 0 {
                break;
            }
            if cur < m && cur + d >= 0 && cur + d < n {
                out.push((cur as u32, (cur + d) as u32));
            }
            p -= 1;
        } else if !flag && cur == r0 {
            // value carried over from the level below without an edit
            if cur < 0 {
                break;
            }
            p -= 1;
        } else if next + 1 == r0 {
            // deletion of s1[next]
            if next < 0 {
                break;
            }
            p -= 1;
            d += 1;
        } else {
            // insertion of s2[prev + d - 1]
            debug_assert_eq!(prev, r0);
            if prev < 0 || (scratch.start_of(p) == -p && d == -p + 1) {
                break;
            }
            p -= 1;
            d -= 1;
        }
    }
    out[first..].reverse();
}

/// Convenience wrapper for strings in any length order: runs
/// [`frontier_distance`] + [`traceback`] and reports the pairs as
/// `(index in a, index in b)`. Returns the distance (`usize::MAX` if it
/// exceeds the threshold, in which case `out` is left empty).
pub fn align(
    a: &[TraversalCharacter],
    b: &[TraversalCharacter],
    k: usize,
    scratch: &mut FrontierScratch,
    out: &mut Vec<(u32, u32)>,
) -> usize {
    out.clear();
    if a.len() <= b.len() {
        let dist = frontier_distance(a, b, k, scratch);
        traceback(a, b, scratch, out);
        dist
    } else {
        let dist = frontier_distance(b, a, k, scratch);
        traceback(b, a, scratch, out);
        for pr in out.iter_mut() {
            *pr = (pr.1, pr.0);
        }
        dist
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded_string_edit_distance_with_structure as reference;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize
        }
    }

    fn random_string(rng: &mut Lcg, len: usize, alphabet: usize, spread: usize) -> Vec<TraversalCharacter> {
        (0..len)
            .map(|i| TraversalCharacter {
                char: (rng.next() % alphabet) as i32,
                sum: (len - i) as i32 + (rng.next() % (spread + 1)) as i32,
                diff: (rng.next() % (2 * spread + 1)) as i32 - spread as i32,
            })
            .collect()
    }

    /// Cost of an alignment given by its pairs, plus sanity of the pairs.
    fn alignment_cost(a: &[TraversalCharacter], b: &[TraversalCharacter], pairs: &[(u32, u32)]) -> usize {
        for w in pairs.windows(2) {
            assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1, "pairs not strictly increasing: {pairs:?}");
        }
        let subs = pairs
            .iter()
            .filter(|&&(i, j)| a[i as usize].char != b[j as usize].char)
            .count();
        for &(i, j) in pairs {
            assert!((i as usize) < a.len() && (j as usize) < b.len());
        }
        a.len() + b.len() - 2 * pairs.len() + subs
    }

    #[test]
    fn same_distance_as_two_row_dp_and_traceback_has_that_cost() {
        let mut rng = Lcg(2024);
        let mut scratch = FrontierScratch::new();
        let mut pairs = Vec::new();
        let (mut finished, mut total) = (0usize, 0usize);
        for round in 0..60_000 {
            let alphabet = 1 + rng.next() % 4;
            let spread = [0, 0, 1, 2, 5][rng.next() % 5];
            let la = rng.next() % 14;
            let lb = la + rng.next() % 6;
            let a = random_string(&mut rng, la, alphabet, spread);
            let mut b = if round % 3 == 0 {
                // perturbed copy: keeps structure mostly compatible
                let mut b = a.clone();
                for _ in 0..rng.next() % 4 {
                    let pos = rng.next() % (b.len() + 1);
                    match rng.next() % 3 {
                        0 if !b.is_empty() => {
                            b.remove(pos.min(b.len() - 1));
                        }
                        1 => b.insert(pos, random_string(&mut rng, 1, alphabet, spread).remove(0)),
                        _ if !b.is_empty() => {
                            let q = pos.min(b.len() - 1);
                            b[q].char = (rng.next() % alphabet) as i32;
                        }
                        _ => {}
                    }
                }
                b
            } else {
                random_string(&mut rng, lb, alphabet, spread)
            };
            let mut a = a;
            if a.len() > b.len() {
                std::mem::swap(&mut a, &mut b);
            }
            for k in [0usize, 1, 2, 3, 5, 8, 30] {
                total += 1;
                if b.len() - a.len() > k {
                    assert_eq!(frontier_distance(&a, &b, k, &mut scratch), usize::MAX);
                    continue;
                }
                let want = reference(&a, &b, k);
                let got = frontier_distance(&a, &b, k, &mut scratch);
                assert_eq!(got, want, "k={k} a={a:?} b={b:?}");
                pairs.clear();
                traceback(&a, &b, &scratch, &mut pairs);
                if want == usize::MAX {
                    assert!(pairs.is_empty());
                    continue;
                }
                finished += 1;
                // The traced alignment is a real alignment; its plain edit
                // cost can only be <= the constrained distance (the DP may
                // carry a value over a level without an edit).
                let cost = alignment_cost(&a, &b, &pairs);
                assert!(cost <= want, "k={k} cost={cost} dist={want} a={a:?} b={b:?} pairs={pairs:?}");
                // and `align` in the swapped order mirrors it
                if a.len() < b.len() {
                    let mut sw = Vec::new();
                    let d2 = align(&b, &a, k, &mut FrontierScratch::new(), &mut sw);
                    assert_eq!(d2, want);
                    assert_eq!(sw.len(), pairs.len());
                    assert!(sw.iter().zip(&pairs).all(|(x, y)| x.0 == y.1 && x.1 == y.0));
                }
            }
        }
        assert!(finished * 4 > total, "too few finished runs: {finished}/{total}");
    }
}
