//! Lint/Syntax - Reports parser-version syntax errors as offenses.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/lint/syntax.rb

use crate::ast;
use crate::cops::{CheckContext, Cop};
use crate::offense::{Offense, Severity};
use ruby_prism::Node;

#[derive(Default)]
pub struct Syntax;

impl Syntax {
    pub fn new() -> Self {
        Self
    }
}

impl Cop for Syntax {
    fn name(&self) -> &'static str {
        "Lint/Syntax"
    }

    fn severity(&self) -> Severity {
        Severity::Fatal
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        if ctx.target_ruby_version >= 3.1 {
            return vec![];
        }

        hash_value_omission_syntax_errors(node, ctx)
    }
}

fn hash_value_omission_syntax_errors(
    node: &ruby_prism::ProgramNode,
    ctx: &CheckContext,
) -> Vec<Offense> {
    let mut offenses = Vec::new();

    ast::walk(&node.as_node(), |node, _ancestors| match node {
        Node::HashNode { .. } => {
            if let Some(hash) = node.as_hash_node() {
                check_hash_elements(hash.elements().iter().collect(), ctx, &mut offenses);
            }
        }
        Node::KeywordHashNode { .. } => {
            if let Some(hash) = node.as_keyword_hash_node() {
                check_hash_elements(hash.elements().iter().collect(), ctx, &mut offenses);
            }
        }
        _ => {}
    });

    if let Some(offset) = offenses.last().map(|offense| offense.location.start_byte) {
        if has_later_method_definition(ctx.source, offset) {
            let eof = ctx.source.len();
            offenses.push(syntax_offense(ctx, "$end", eof, eof));
        }
    }

    offenses
}

fn check_hash_elements(elements: Vec<Node>, ctx: &CheckContext, offenses: &mut Vec<Offense>) {
    if !elements.iter().any(is_value_omission_assoc) {
        return;
    }

    for element in elements {
        let Some(assoc) = element.as_assoc_node() else {
            continue;
        };
        let Some((offset, token)) =
            next_parser_token(ctx.source, assoc.value().location().end_offset())
        else {
            continue;
        };
        offenses.push(syntax_offense(
            ctx,
            token,
            offset,
            offset + token_width(token),
        ));
    }
}

fn is_value_omission_assoc(node: &Node) -> bool {
    let Some(assoc) = node.as_assoc_node() else {
        return false;
    };
    let key = assoc.key();
    let value = assoc.value();
    key.location().start_offset() == value.location().start_offset()
        && key.location().end_offset() == value.location().end_offset()
}

fn next_parser_token(source: &str, offset: usize) -> Option<(usize, &'static str)> {
    let bytes = source.as_bytes();
    let mut i = offset;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }

    let token = match bytes.get(i).copied()? {
        b',' => "tCOMMA",
        b')' => "tRPAREN",
        b'}' => "tRCURLY",
        b']' => "tRBRACK",
        _ => return None,
    };
    Some((i, token))
}

fn token_width(token: &str) -> usize {
    if token == "$end" { 0 } else { 1 }
}

fn has_later_method_definition(source: &str, offset: usize) -> bool {
    source[offset..]
        .lines()
        .skip(1)
        .any(|line| line.trim_start().starts_with("def "))
}

fn syntax_offense(ctx: &CheckContext, token: &str, start: usize, end: usize) -> Offense {
    let message = format!(
        "unexpected token {}\n(Using Ruby {} parser; configure using `TargetRubyVersion` parameter, under `AllCops`)",
        token,
        ruby_version(ctx.target_ruby_version)
    );
    ctx.offense_with_range("Lint/Syntax", &message, Severity::Fatal, start, end)
}

fn ruby_version(version: f64) -> String {
    format!("{version:.1}")
}

crate::register_cop!("Lint/Syntax", |_cfg| { Some(Box::new(Syntax::new())) });
