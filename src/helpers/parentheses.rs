//! Shared helpers for reasoning about parenthesized Ruby syntax.
//!
//! This mirrors RuboCop's split between AST policy in cops and small
//! parenthesis syntax helpers in shared code.

use crate::offense::Location;
use ruby_prism::Node;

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
