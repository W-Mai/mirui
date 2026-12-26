//! Role-based line-indexed scalable UTF-8 text buffer ([`IndexedTextBuffer`]).
//!
//! Publicly exposes only the [`TextBufferBackend`] storage role (*O(1)* length/line count,
//! *O(log N)* line/byte lookups and mid-document edits, *O(1)* structural clone). The internal
//! balanced chunked B-tree representation with `Rc` copy-on-write stays private so it can evolve
//! without API churn and compiles cleanly on targets without atomic RMW (`riscv32imc`).

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use super::storage::count_newlines;
use super::{TextBufferBackend, TextChange, TextEditError};

const LEAF_MAX: usize = 512;
const LEAF_TARGET: usize = 384;
const NODE_MAX: usize = 8;

/// Apply a UTF-8 boundary-checked edit in-place on a single leaf buffer while refreshing its
/// newline count. Returns `false` if the result would exceed `LEAF_MAX`.
fn replace_leaf_bytes(
    text: &mut String,
    newlines: &mut usize,
    range: Range<usize>,
    replacement: &str,
) -> bool {
    let new_len = text.len() - range.len() + replacement.len();
    if new_len > LEAF_MAX {
        return false;
    }
    if new_len == 0 {
        // Caller handles empty-root vs empty-child removal; safe when root is leaf.
        text.clear();
        *newlines = 0;
        return true;
    }
    text.replace_range(range, replacement);
    *newlines = count_newlines(text.as_bytes());
    true
}

#[derive(Clone, Debug)]
enum Node {
    Leaf {
        text: String,
        newlines: usize,
    },
    Internal {
        children: Vec<Rc<Node>>,
        bytes: usize,
        newlines: usize,
        height: u8,
    },
}

impl Node {
    fn empty_leaf() -> Self {
        Self::Leaf {
            text: String::new(),
            newlines: 0,
        }
    }

    fn leaf(text: String) -> Self {
        let newlines = count_newlines(text.as_bytes());
        Self::Leaf { text, newlines }
    }

    fn internal(children: Vec<Rc<Node>>) -> Self {
        debug_assert!(!children.is_empty());
        let height = children[0].height() + 1;
        let mut bytes = 0usize;
        let mut newlines = 0usize;
        for child in &children {
            debug_assert_eq!(child.height() + 1, height);
            bytes += child.bytes();
            newlines += child.newlines();
        }
        Self::Internal {
            children,
            bytes,
            newlines,
            height,
        }
    }

    #[inline]
    fn bytes(&self) -> usize {
        match self {
            Self::Leaf { text, .. } => text.len(),
            Self::Internal { bytes, .. } => *bytes,
        }
    }

    #[inline]
    fn newlines(&self) -> usize {
        match self {
            Self::Leaf { newlines, .. } => *newlines,
            Self::Internal { newlines, .. } => *newlines,
        }
    }

    #[inline]
    fn height(&self) -> u8 {
        match self {
            Self::Leaf { .. } => 0,
            Self::Internal { height, .. } => *height,
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.bytes() == 0
    }

    fn is_char_boundary(&self, byte: usize) -> bool {
        if byte == 0 || byte == self.bytes() {
            return true;
        }
        if byte > self.bytes() {
            return false;
        }
        let mut cur = self;
        let mut rem = byte;
        loop {
            match cur {
                Self::Leaf { text, .. } => return text.is_char_boundary(rem),
                Self::Internal { children, .. } => {
                    let mut chosen = None;
                    for child in children {
                        let cb = child.bytes();
                        if rem < cb {
                            chosen = Some(child);
                            break;
                        }
                        if rem == cb {
                            // Leaf boundaries are always valid UTF-8 char boundaries.
                            return true;
                        }
                        rem -= cb;
                    }
                    let Some(next) = chosen else {
                        return false;
                    };
                    cur = next;
                }
            }
        }
    }

    fn byte_to_line(&self, byte: usize) -> usize {
        let mut cur = self;
        let mut rem = byte.min(self.bytes());
        let mut lines = 0usize;
        loop {
            match cur {
                Self::Leaf { text, .. } => {
                    return lines + count_newlines(&text.as_bytes()[..rem.min(text.len())]);
                }
                Self::Internal { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let cb = child.bytes();
                        if rem <= cb {
                            cur = child;
                            descended = true;
                            break;
                        }
                        lines += child.newlines();
                        rem -= cb;
                    }
                    if !descended {
                        return lines;
                    }
                }
            }
        }
    }

    /// Return the UTF-8 byte offset immediately after the `n`-th newline (`n >= 1`, 1-based),
    /// i.e. the start offset of 0-based line `n`, or `None` if fewer than `n` newlines exist.
    fn line_start_offset(&self, line: usize) -> Option<usize> {
        if line == 0 {
            return Some(0);
        }
        if line > self.newlines() {
            return None;
        }
        let mut cur = self;
        let mut target_nl = line; // find the `target_nl`-th '\n' (1-based) and return byte right after it
        let mut offset = 0usize;
        loop {
            match cur {
                Self::Leaf { text, .. } => {
                    let mut seen = 0usize;
                    for (i, &b) in text.as_bytes().iter().enumerate() {
                        if b == b'\n' {
                            seen += 1;
                            if seen == target_nl {
                                return Some(offset + i + 1);
                            }
                        }
                    }
                    return None;
                }
                Self::Internal { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let cn = child.newlines();
                        if target_nl <= cn {
                            cur = child;
                            descended = true;
                            break;
                        }
                        target_nl -= cn;
                        offset += child.bytes();
                    }
                    if !descended {
                        return None;
                    }
                }
            }
        }
    }

    fn chunk_at(&self, byte: usize) -> &str {
        if byte >= self.bytes() {
            return "";
        }
        let mut cur = self;
        let mut rem = byte;
        loop {
            match cur {
                Self::Leaf { text, .. } => return &text[rem..],
                Self::Internal { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let cb = child.bytes();
                        if rem < cb {
                            cur = child;
                            descended = true;
                            break;
                        }
                        rem -= cb;
                    }
                    if !descended {
                        return "";
                    }
                }
            }
        }
    }

    fn chunk_before(&self, byte: usize) -> &str {
        if byte == 0 || self.is_empty() {
            return "";
        }
        let mut cur = self;
        let mut rem = byte.min(self.bytes());
        loop {
            match cur {
                Self::Leaf { text, .. } => return &text[..rem],
                Self::Internal { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let cb = child.bytes();
                        if rem <= cb {
                            cur = child;
                            descended = true;
                            break;
                        }
                        rem -= cb;
                    }
                    if !descended {
                        return "";
                    }
                }
            }
        }
    }

    /// Read-only pre-check for `try_replace_in_leaf` so shared CoW trees (`Rc::strong_count > 1`)
    /// never clone spine nodes before falling back to `split_node`.
    fn can_replace_in_leaf(&self, range: Range<usize>, replacement_len: usize) -> bool {
        match self {
            Self::Leaf { text, .. } => {
                let new_len = text.len() - range.len() + replacement_len;
                new_len <= LEAF_MAX
            }
            Self::Internal { children, .. } => {
                let mut offset = 0usize;
                for child in children {
                    let cb = child.bytes();
                    if range.start >= offset && range.end <= offset + cb {
                        let local = (range.start - offset)..(range.end - offset);
                        if cb - local.len() + replacement_len == 0 {
                            return false;
                        }
                        return child.can_replace_in_leaf(local, replacement_len);
                    }
                    offset += cb;
                    if offset > range.start {
                        return false;
                    }
                }
                false
            }
        }
    }

    /// Fast-path in-place replacement when `range` lies strictly within one leaf and the edited
    /// leaf stays non-empty and within `LEAF_MAX`. Returns `true` if handled in place.
    fn try_replace_in_leaf(&mut self, range: Range<usize>, replacement: &str) -> bool {
        match self {
            Self::Leaf { text, newlines } => replace_leaf_bytes(text, newlines, range, replacement),
            Self::Internal {
                children,
                bytes,
                newlines,
                ..
            } => {
                let mut offset = 0usize;
                for child in children.iter_mut() {
                    let cb = child.bytes();
                    if range.start >= offset && range.end <= offset + cb {
                        let local = (range.start - offset)..(range.end - offset);
                        // Avoid leaving an empty non-root leaf in an internal node.
                        if cb - local.len() + replacement.len() == 0 {
                            return false;
                        }
                        let old_b = cb;
                        let old_nl = child.newlines();
                        if Rc::make_mut(child).try_replace_in_leaf(local, replacement) {
                            let new_b = child.bytes();
                            let new_nl = child.newlines();
                            *bytes = *bytes - old_b + new_b;
                            *newlines = *newlines - old_nl + new_nl;
                            return true;
                        }
                        return false;
                    }
                    offset += cb;
                    if offset > range.start {
                        return false;
                    }
                }
                false
            }
        }
    }

    /// Check whether bytes in `range` exactly equal `text` without allocating.
    fn range_eq_str(&self, range: Range<usize>, text: &str) -> bool {
        if range.len() != text.len() {
            return false;
        }
        let mut pos = range.start;
        let mut expected = text.as_bytes();
        while !expected.is_empty() {
            let chunk = self.chunk_at(pos);
            if chunk.is_empty() {
                return false;
            }
            let take = chunk.len().min(expected.len());
            if chunk.as_bytes()[..take] != expected[..take] {
                return false;
            }
            pos += take;
            expected = &expected[take..];
        }
        true
    }
}

/// Build a balanced tree bottom-up from UTF-8 `text` in O(N).
fn build_tree_from_str(text: &str) -> Rc<Node> {
    if text.is_empty() {
        return Rc::new(Node::empty_leaf());
    }
    let mut level: Vec<Rc<Node>> = Vec::with_capacity(text.len().div_ceil(LEAF_TARGET));
    let mut pos = 0usize;
    while pos < text.len() {
        let rem = text.len() - pos;
        let end = if rem <= LEAF_MAX {
            text.len()
        } else {
            let mut split = pos + LEAF_TARGET;
            while split > pos && !text.is_char_boundary(split) {
                split -= 1;
            }
            if split == pos {
                split = pos + text[pos..].chars().next().map_or(rem, char::len_utf8);
            }
            split
        };
        level.push(Rc::new(Node::leaf(String::from(&text[pos..end]))));
        pos = end;
    }

    while level.len() > 1 {
        let mut next_level = Vec::with_capacity(level.len().div_ceil(NODE_MAX));
        let mut rem = level.len();
        let mut iter = level.into_iter();
        while rem > 0 {
            // Balance the final two groups when `rem == NODE_MAX + 1` so we never emit a
            // degenerate 1-child internal node.
            let take = if rem > NODE_MAX && rem <= NODE_MAX + 1 {
                rem / 2
            } else {
                rem.min(NODE_MAX)
            };
            let mut group = Vec::with_capacity(take);
            for _ in 0..take {
                if let Some(child) = iter.next() {
                    group.push(child);
                }
            }
            next_level.push(Rc::new(Node::internal(group)));
            rem -= take;
        }
        level = next_level;
    }
    level.pop().unwrap_or_else(|| Rc::new(Node::empty_leaf()))
}

fn unwrap_unary_root(mut node: Rc<Node>) -> Rc<Node> {
    while let Node::Internal { children, .. } = node.as_ref() {
        if children.len() == 1 {
            node = Rc::clone(&children[0]);
        } else {
            break;
        }
    }
    node
}

/// Split `node` at validated UTF-8 char boundary `byte` into `(left, right)`, stripping empty
/// trees down to `None`.
fn split_node(node: Rc<Node>, byte: usize) -> (Option<Rc<Node>>, Option<Rc<Node>>) {
    let total = node.bytes();
    if byte == 0 {
        return (None, (!node.is_empty()).then_some(node));
    }
    if byte >= total {
        return ((!node.is_empty()).then_some(node), None);
    }

    match node.as_ref() {
        Node::Leaf { text, .. } => {
            let left = Rc::new(Node::leaf(String::from(&text[..byte])));
            let right = Rc::new(Node::leaf(String::from(&text[byte..])));
            (Some(left), Some(right))
        }
        Node::Internal { children, .. } => {
            let mut left_parts: Vec<Rc<Node>> = Vec::new();
            let mut right_parts: Vec<Rc<Node>> = Vec::new();
            let mut rem = byte;
            let mut split_done = false;
            for child in children {
                let cb = child.bytes();
                if !split_done {
                    if rem == 0 {
                        split_done = true;
                        right_parts.push(Rc::clone(child));
                    } else if rem < cb {
                        let (l, r) = split_node(Rc::clone(child), rem);
                        if let Some(l) = l {
                            left_parts.push(l);
                        }
                        if let Some(r) = r {
                            right_parts.push(r);
                        }
                        split_done = true;
                    } else {
                        left_parts.push(Rc::clone(child));
                        rem -= cb;
                    }
                } else {
                    right_parts.push(Rc::clone(child));
                }
            }
            let left = concat_many(left_parts);
            let right = concat_many(right_parts);
            (left, right)
        }
    }
}

fn concat_many(nodes: Vec<Rc<Node>>) -> Option<Rc<Node>> {
    let mut acc: Option<Rc<Node>> = None;
    for node in nodes {
        if node.is_empty() {
            continue;
        }
        acc = match acc {
            None => Some(node),
            Some(prev) => Some(concat_non_empty(prev, node)),
        };
    }
    acc
}

fn concat_opt(left: Option<Rc<Node>>, right: Option<Rc<Node>>) -> Option<Rc<Node>> {
    match (left, right) {
        (None, r) => r,
        (l, None) => l,
        (Some(l), Some(r)) => Some(concat_non_empty(l, r)),
    }
}

/// Join two non-empty balanced trees into one balanced tree.
fn concat_non_empty(left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    let hl = left.height();
    let hr = right.height();
    if hl == hr {
        // Coalesce tiny adjacent leaves so repeated small edits never fragment into 1-byte leaves.
        if hl == 0 && left.bytes() + right.bytes() <= LEAF_MAX {
            let (Node::Leaf { text: lt, .. }, Node::Leaf { text: rt, .. }) =
                (left.as_ref(), right.as_ref())
            else {
                unreachable!();
            };
            let mut merged = String::with_capacity(lt.len() + rt.len());
            merged.push_str(lt);
            merged.push_str(rt);
            return Rc::new(Node::leaf(merged));
        }
        if hl > 0 {
            let (Node::Internal { children: lc, .. }, Node::Internal { children: rc, .. }) =
                (left.as_ref(), right.as_ref())
            else {
                unreachable!();
            };
            if lc.len() + rc.len() <= NODE_MAX {
                let mut combined = Vec::with_capacity(lc.len() + rc.len());
                combined.extend(lc.iter().cloned());
                combined.extend(rc.iter().cloned());
                return Rc::new(Node::internal(combined));
            }
        }
        return Rc::new(Node::internal(vec![left, right]));
    }

    if hl > hr {
        match insert_right(left, right) {
            JoinResult::Single(node) => node,
            JoinResult::Split(a, b) => Rc::new(Node::internal(vec![a, b])),
        }
    } else {
        match insert_left(left, right) {
            JoinResult::Single(node) => node,
            JoinResult::Split(a, b) => Rc::new(Node::internal(vec![a, b])),
        }
    }
}

enum JoinResult {
    Single(Rc<Node>),
    Split(Rc<Node>, Rc<Node>),
}

fn split_children(mut children: Vec<Rc<Node>>) -> JoinResult {
    if children.len() <= NODE_MAX {
        return JoinResult::Single(Rc::new(Node::internal(children)));
    }
    let mid = children.len() / 2;
    let right_children = children.split_off(mid);
    JoinResult::Split(
        Rc::new(Node::internal(children)),
        Rc::new(Node::internal(right_children)),
    )
}

/// Attach `right` (height `hr < hl`) onto the right spine of `left` (height `hl`).
fn insert_right(left: Rc<Node>, right: Rc<Node>) -> JoinResult {
    let hl = left.height();
    let hr = right.height();
    debug_assert!(hl > hr);
    let Node::Internal { children, .. } = left.as_ref() else {
        unreachable!();
    };
    let mut new_children: Vec<Rc<Node>> = children.clone();
    if hl == hr + 1 {
        // Merge tiny adjacent leaves at the seam when possible.
        if hr == 0
            && let Some(last) = new_children.last()
            && last.bytes() + right.bytes() <= LEAF_MAX
        {
            let prev = new_children.pop().unwrap();
            new_children.push(concat_non_empty(prev, right));
            return split_children(new_children);
        }
        new_children.push(right);
        return split_children(new_children);
    }

    let last = new_children.pop().unwrap();
    match insert_right(last, right) {
        JoinResult::Single(merged) => new_children.push(merged),
        JoinResult::Split(a, b) => {
            new_children.push(a);
            new_children.push(b);
        }
    }
    split_children(new_children)
}

/// Attach `left` (height `hl < hr`) onto the left spine of `right` (height `hr`).
fn insert_left(left: Rc<Node>, right: Rc<Node>) -> JoinResult {
    let hl = left.height();
    let hr = right.height();
    debug_assert!(hl < hr);
    let Node::Internal { children, .. } = right.as_ref() else {
        unreachable!();
    };
    let mut new_children: Vec<Rc<Node>> = Vec::with_capacity(children.len() + 1);
    if hr == hl + 1 {
        if hl == 0
            && let Some(first) = children.first()
            && left.bytes() + first.bytes() <= LEAF_MAX
        {
            new_children.push(concat_non_empty(left, Rc::clone(first)));
            new_children.extend(children[1..].iter().cloned());
            return split_children(new_children);
        }
        new_children.push(left);
        new_children.extend(children.iter().cloned());
        return split_children(new_children);
    }

    match insert_left(left, Rc::clone(&children[0])) {
        JoinResult::Single(merged) => new_children.push(merged),
        JoinResult::Split(a, b) => {
            new_children.push(a);
            new_children.push(b);
        }
    }
    new_children.extend(children[1..].iter().cloned());
    split_children(new_children)
}

/// Scalable line-indexed UTF-8 buffer implementing [`TextBufferBackend`] for multi-line and
/// large source documents (`no_std + alloc`, zero atomics).
///
/// Provides O(1) length/line-count/clone and O(log N) byte/line indexing and edits without
/// exposing any internal tree data structure in the public API.
#[derive(Clone, Debug)]
pub struct IndexedTextBuffer {
    root: Rc<Node>,
    capacity_limit: Option<usize>,
}

impl Default for IndexedTextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl IndexedTextBuffer {
    /// Construct an empty, unbounded line-indexed text buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: Rc::new(Node::empty_leaf()),
            capacity_limit: None,
        }
    }

    /// Construct a line-indexed text buffer initialized with `text`.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            root: build_tree_from_str(text),
            capacity_limit: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn verify_invariants(&self) {
        fn check(node: &Node, is_root: bool) -> (usize, usize, u8) {
            match node {
                Node::Leaf { text, newlines } => {
                    if !is_root {
                        assert!(!text.is_empty(), "non-root leaf must not be empty");
                    }
                    assert!(
                        text.len() <= LEAF_MAX || text.chars().count() == 1,
                        "leaf exceeded LEAF_MAX ({} > {})",
                        text.len(),
                        LEAF_MAX
                    );
                    assert_eq!(*newlines, count_newlines(text.as_bytes()));
                    (text.len(), *newlines, 0)
                }
                Node::Internal {
                    children,
                    bytes,
                    newlines,
                    height,
                } => {
                    assert!(!children.is_empty());
                    assert!(children.len() <= NODE_MAX);
                    let mut sum_b = 0usize;
                    let mut sum_nl = 0usize;
                    for child in children {
                        let (cb, cnl, ch) = check(child, false);
                        assert_eq!(ch + 1, *height, "B-tree child height mismatch");
                        sum_b += cb;
                        sum_nl += cnl;
                    }
                    assert_eq!(sum_b, *bytes);
                    assert_eq!(sum_nl, *newlines);
                    (sum_b, sum_nl, *height)
                }
            }
        }
        let _ = check(&self.root, true);
    }
}

impl From<&str> for IndexedTextBuffer {
    fn from(value: &str) -> Self {
        Self::from_text(value)
    }
}

impl TextBufferBackend for IndexedTextBuffer {
    #[inline]
    fn len(&self) -> usize {
        self.root.bytes()
    }

    #[inline]
    fn capacity(&self) -> Option<usize> {
        self.capacity_limit
    }

    fn set_capacity(&mut self, capacity: usize) -> Result<(), TextEditError> {
        let len = self.len();
        if capacity < len {
            return Err(TextEditError::Capacity {
                required: len,
                capacity,
            });
        }
        self.capacity_limit = Some(capacity);
        Ok(())
    }

    #[inline]
    fn is_char_boundary(&self, byte: usize) -> bool {
        self.root.is_char_boundary(byte)
    }

    #[inline]
    fn line_count(&self) -> usize {
        self.root.newlines() + 1
    }

    #[inline]
    fn byte_to_line(&self, byte: usize) -> usize {
        self.root.byte_to_line(byte)
    }

    fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let start = self.root.line_start_offset(line)?;
        let end = self
            .root
            .line_start_offset(line + 1)
            .unwrap_or_else(|| self.len());
        Some(start..end)
    }

    #[inline]
    fn chunk_at(&self, byte: usize) -> &str {
        self.root.chunk_at(byte)
    }

    #[inline]
    fn chunk_before(&self, byte: usize) -> &str {
        self.root.chunk_before(byte)
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
    ) -> Result<Option<TextChange>, TextEditError> {
        if range.start > range.end {
            return Err(TextEditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        let cur_len = self.len();
        if range.start > cur_len || !self.is_char_boundary(range.start) {
            return Err(TextEditError::InvalidBoundary {
                offset: range.start,
            });
        }
        if range.end > cur_len || !self.is_char_boundary(range.end) {
            return Err(TextEditError::InvalidBoundary { offset: range.end });
        }
        let required = (cur_len - range.len()).saturating_add(text.len());
        if let Some(cap) = self.capacity_limit
            && required > cap
        {
            return Err(TextEditError::Capacity {
                required,
                capacity: cap,
            });
        }
        if self.root.range_eq_str(range.clone(), text) {
            return Ok(None);
        }

        let old_line_start = self.byte_to_line(range.start);
        let old_line_end = self.byte_to_line(range.end) + 1;
        let new_line_count = count_newlines(text.as_bytes()) + 1;

        // Fast path: single-leaf edit staying within LEAF_MAX (99% of interactive keystrokes).
        // Pre-check read-only on shared CoW trees so we never clone spine nodes unnecessarily.
        let fast_eligible = Rc::strong_count(&self.root) == 1
            || self.root.can_replace_in_leaf(range.clone(), text.len());
        if !fast_eligible || !Rc::make_mut(&mut self.root).try_replace_in_leaf(range.clone(), text)
        {
            let root = core::mem::replace(&mut self.root, Rc::new(Node::empty_leaf()));
            let (before_end, suffix) = split_node(root, range.end);
            let (prefix, _deleted) = match before_end {
                Some(tree) => split_node(tree, range.start),
                None => (None, None),
            };
            let middle = (!text.is_empty()).then(|| build_tree_from_str(text));
            let joined = concat_opt(concat_opt(prefix, middle), suffix);
            self.root = joined.map_or_else(|| Rc::new(Node::empty_leaf()), unwrap_unary_root);
        }

        Ok(Some(TextChange {
            old_start: range.start,
            old_end: range.end,
            new_len: text.len(),
            old_line_start,
            old_line_end,
            new_line_count,
        }))
    }

    fn clone_box(&self) -> Box<dyn TextBufferBackend> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/ui/widgets/text_document/indexed.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../../proofs/kani/ui/widgets/text_document.rs"]
mod kani_proofs;
