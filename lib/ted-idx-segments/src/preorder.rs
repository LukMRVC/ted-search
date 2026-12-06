//! Preorder arrays of a tree and the hash of a clipped preorder fragment.

use indextree::NodeId;
use ted_search::{LabelId, ParsedTree};

pub(crate) const NONE: u32 = u32::MAX;

/// Base of the polynomial hash (odd, so arithmetic modulo 2^64 is fine).
const BASE: u64 = 0x9E37_79B9_7F4A_7C15;

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Hash of one symbol `(label, clipped size)`. `csize == 0` is the CLIP marker
/// (a real subtree size is always >= 1).
#[inline]
fn sym(label: LabelId, csize: u32) -> u64 {
    splitmix64(((label as u32 as u64) << 32) | csize as u64)
}

/// `BASE^i` for `i = 0..=n`.
pub(crate) fn powers(n: usize) -> Vec<u64> {
    let mut pw = Vec::with_capacity(n + 1);
    let mut x = 1u64;
    for _ in 0..=n {
        pw.push(x);
        x = x.wrapping_mul(BASE);
    }
    pw
}

/// A tree as preorder arrays (position = preorder rank, 0-based).
pub struct Pre {
    pub label: Vec<LabelId>,
    /// Subtree size including the node itself; the subtree of the node at
    /// position `i` is the interval `[i, i + size[i])`.
    pub size: Vec<u32>,
    /// Number of proper ancestors.
    pub depth: Vec<u32>,
    /// Preorder position of the parent, `NONE` for the root.
    pub parent: Vec<u32>,
    /// `h[i]` = Horner hash of the UNCLIPPED symbols of positions `0..i`.
    h: Vec<u64>,
    /// `clip_delta[i]` = `sym(label, CLIP) - sym(label, size)` (wrapping).
    clip_delta: Vec<u64>,
}

impl Pre {
    /// Preorder arrays of `tree`. With `mirrored` the children of every node are
    /// visited right-to-left, i.e. the result is the preorder of the mirror
    /// image of the tree (= the reversed postorder of the tree itself).
    pub fn new(tree: &ParsedTree, mirrored: bool) -> Self {
        let n = tree.count();
        let mut label = Vec::with_capacity(n);
        let mut depth = Vec::with_capacity(n);
        let mut parent = Vec::with_capacity(n);
        if let Some(root) = tree.iter().next() {
            let root = tree.get_node_id(root).expect("root id");
            let mut stack: Vec<(NodeId, u32, u32)> = vec![(root, NONE, 0)];
            while let Some((nid, par, dep)) = stack.pop() {
                let pos = label.len() as u32;
                label.push(*tree.get(nid).expect("node").get());
                parent.push(par);
                depth.push(dep);
                // the child visited first must be pushed last
                if mirrored {
                    for c in nid.children(tree) {
                        stack.push((c, pos, dep + 1));
                    }
                } else {
                    for c in nid.children(tree).rev() {
                        stack.push((c, pos, dep + 1));
                    }
                }
            }
        }
        let n = label.len();
        let mut size = vec![1u32; n];
        for i in (1..n).rev() {
            size[parent[i] as usize] += size[i];
        }
        let mut h = Vec::with_capacity(n + 1);
        let mut clip_delta = Vec::with_capacity(n);
        let mut acc = 0u64;
        h.push(acc);
        for i in 0..n {
            let full = sym(label[i], size[i]);
            acc = acc.wrapping_mul(BASE).wrapping_add(full);
            h.push(acc);
            clip_delta.push(sym(label[i], 0).wrapping_sub(full));
        }
        Self { label, size, depth, parent, h, clip_delta }
    }

    pub fn len(&self) -> usize {
        self.label.len()
    }

    pub fn is_empty(&self) -> bool {
        self.label.is_empty()
    }

    /// Hash of the fragment `[q, e)` (non-empty) as the sequence of
    /// `(label, clipped size)`: the size is replaced by CLIP for every node
    /// whose subtree reaches the last position of the fragment or beyond
    /// (`i + size[i] >= e`).
    ///
    /// The clipped nodes are exactly the ancestors-or-self of the node at
    /// `e - 1` that lie at positions `>= q`, so the hash is the O(1) window of
    /// the unclipped prefix hashes plus one correction per clipped node
    /// (a walk up the parent chain, at most min(len, depth) steps).
    /// `pw[i]` must hold `BASE^i` for `i <= e - q`.
    #[inline]
    pub fn frag_hash(&self, pw: &[u64], q: usize, e: usize) -> u64 {
        debug_assert!(q < e && e <= self.len());
        let len = e - q;
        let mut h = self.h[e].wrapping_sub(self.h[q].wrapping_mul(pw[len]));
        let mut a = e - 1;
        loop {
            h = h.wrapping_add(self.clip_delta[a].wrapping_mul(pw[e - 1 - a]));
            let p = self.parent[a];
            if p == NONE || (p as usize) < q {
                break;
            }
            a = p as usize;
        }
        splitmix64(h ^ (len as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
    }

    /// Reference implementation of [`frag_hash`](Self::frag_hash) straight from
    /// the definition (O(len)); used by the tests.
    pub fn frag_hash_direct(&self, q: usize, e: usize) -> u64 {
        let mut h = 0u64;
        for i in q..e {
            let c = if i + self.size[i] as usize >= e { 0 } else { self.size[i] };
            h = h.wrapping_mul(BASE).wrapping_add(sym(self.label[i], c));
        }
        splitmix64(h ^ ((e - q) as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
    }
}
