//! Shared helpers for reasoning about parenthesized Ruby syntax.
//!
//! This mirrors RuboCop's split between AST policy in cops and small
//! parenthesis syntax helpers in shared code.

use crate::offense::{Correction, Location};
use ruby_prism::Node;

/// A normalized parenthesized expression.
///
/// Prism wraps `(expr)` as a `ParenthesesNode` whose body may be a transparent
/// single-statement `StatementsNode`. This helper stores both the raw body and
/// the effective inner expression so cops can ask syntax questions without
/// repeating that unwrapping and offset plumbing.
pub struct Parenthesized<'pr, 'a> {
    pub body: &'a Node<'pr>,
    pub inner: &'a Node<'pr>,
    source: &'a str,
    pub open: usize,
    pub close: usize,
}

impl<'pr, 'a> Parenthesized<'pr, 'a> {
    pub fn new(
        source: &'a str,
        parens: &'a Node<'pr>,
        body: &'a Node<'pr>,
        inner: &'a Node<'pr>,
    ) -> Self {
        let loc = parens.location();
        Self {
            body,
            inner,
            source,
            open: loc.start_offset(),
            close: loc.end_offset(),
        }
    }

    pub fn source(&self) -> &'a str {
        self.source
    }

    pub fn multiline(&self) -> bool {
        self.source[self.open..self.close].contains('\n')
    }

    pub fn touches_keyword(&self) -> bool {
        touches_keyword(self.source, self.open, self.close)
    }

    pub fn offense_location(&self) -> Location {
        offense_location(self.source, self.open, self.close)
    }

    pub fn remove_correction(&self) -> Correction {
        crate::corrector::parentheses::remove_surrounding_parens(
            self.source,
            self.body,
            self.open,
            self.close,
        )
    }
}

pub fn parentheses(node: &Node) -> bool {
    match node {
        Node::ParenthesesNode { .. } => true,
        Node::CallNode { .. } => node.as_call_node().unwrap().opening_loc().is_some(),
        Node::SuperNode { .. } => node.as_super_node().unwrap().lparen_loc().is_some(),
        Node::YieldNode { .. } => node.as_yield_node().unwrap().lparen_loc().is_some(),
        Node::DefinedNode { .. } => node.as_defined_node().unwrap().lparen_loc().is_some(),
        _ => false,
    }
}

pub fn empty_parentheses(node: &Node) -> bool {
    matches!(node, Node::ParenthesesNode { .. })
        && node.as_parentheses_node().unwrap().body().is_none()
}

/// RuboCop `Parentheses#parens_required?`: removing parens would join adjacent
/// identifier-ish source text.
pub fn parens_required(source: &str, start: usize, end: usize) -> bool {
    let bytes = source.as_bytes();
    let left = start > 0 && bytes[start - 1].is_ascii_lowercase();
    let right = end < bytes.len() && bytes[end].is_ascii_lowercase();
    left || right
}

/// Removing parens would concatenate with nearby keyword/identifier text.
pub fn touches_keyword(source: &str, open: usize, close: usize) -> bool {
    let bytes = source.as_bytes();
    let touches =
        |b: u8, with_q: bool| b.is_ascii_alphanumeric() || b == b'_' || (with_q && b == b'?');
    (open > 0 && touches(bytes[open - 1], true))
        || (close < bytes.len() && touches(bytes[close], false))
}

pub fn with_inner<F, R>(body: &Node, f: F) -> R
where
    F: FnOnce(&Node) -> R,
{
    if let Node::StatementsNode { .. } = body {
        let stmts = body.as_statements_node().unwrap();
        let mut iter = stmts.body().iter();
        if let Some(first) = iter.next() {
            if iter.next().is_none() {
                return f(&first);
            }
        }
    }
    f(body)
}

/// Inner-content offsets, unwrapping a single-statement `StatementsNode` so
/// replacements skip Prism's transparent wrapper.
pub fn inner_offsets(body: &Node) -> (usize, usize) {
    if let Node::StatementsNode { .. } = body {
        let stmts = body.as_statements_node().unwrap();
        let mut iter = stmts.body().iter();
        if let Some(first) = iter.next() {
            if iter.next().is_none() {
                let loc = first.location();
                return (loc.start_offset(), loc.end_offset());
            }
        }
    }
    let loc = body.location();
    (loc.start_offset(), loc.end_offset())
}

/// Multi-line parens widen the offense range to the end of the first line
/// so editor highlights only mark the `(` row, not the closing `)` row.
pub fn offense_location(source: &str, open: usize, close: usize) -> Location {
    let loc = Location::from_offsets(source, open, close);
    if loc.line == loc.last_line {
        return loc;
    }
    let bytes = source.as_bytes();
    let mut end_of_first_line = open;
    while end_of_first_line < bytes.len() && bytes[end_of_first_line] != b'\n' {
        end_of_first_line += 1;
    }
    let mut col = 0u32;
    for (idx, ch) in source.char_indices() {
        if idx >= end_of_first_line {
            break;
        }
        if ch == '\n' {
            col = 0;
        } else {
            col += 1;
        }
    }
    Location::new(loc.line, loc.column, loc.line, col)
}
