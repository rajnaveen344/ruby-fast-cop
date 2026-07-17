//! Lint/Syntax - Reports parser-version syntax errors as offenses.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/lint/syntax.rb

use crate::ast;
use crate::cops::{CheckContext, Cop};
use crate::offense::{Location, Offense, Severity};
use ruby_prism::Node;
use std::collections::HashSet;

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

/// Convert Prism parser diagnostics into RuboCop's mandatory `Lint/Syntax`
/// offenses. Parser failures are reported even when `--only` does not select
/// `Lint/Syntax`, and no regular cops run against Prism's recovery AST.
pub(crate) fn parse_error_offenses(
    result: &ruby_prism::ParseResult<'_>,
    source: &str,
    filename: &str,
    target_ruby_version: f64,
) -> Vec<Offense> {
    let mut diagnostics: Vec<_> = result
        .errors()
        .filter(|diagnostic| is_rubocop_syntax_diagnostic(diagnostic.message()))
        .map(|diagnostic| {
            let location = diagnostic.location();
            (
                location.start_offset(),
                location.end_offset(),
                diagnostic.message().to_owned(),
            )
        })
        .collect();

    // Prism can expose both its concrete recovery delimiter and the generic
    // top-level recovery diagnostic at one location. RuboCop's parser frontend
    // chooses one: concrete `)` errors, but generic recovery for `]`/`}`.
    let ranges_with_paren_error: HashSet<_> = diagnostics
        .iter()
        .filter(|(_, _, message)| message.contains("expected a `)`"))
        .map(|(start, end, _)| (*start, *end))
        .collect();
    let ranges_with_generic_recovery: HashSet<_> = diagnostics
        .iter()
        .filter(|(_, _, message)| {
            message.contains("assuming it is closing the parent top level context")
        })
        .map(|(start, end, _)| (*start, *end))
        .collect();
    diagnostics.retain(|(start, end, message)| {
        let range = (*start, *end);
        if message.contains("assuming it is closing the parent top level context") {
            return !ranges_with_paren_error.contains(&range);
        }
        if message.contains("expected a `]`") || message.contains("expected a `}`") {
            return !ranges_with_generic_recovery.contains(&range);
        }
        true
    });
    diagnostics.sort_by_key(|(start, end, _)| (*start, *end));

    diagnostics
        .into_iter()
        .map(|(start, end, diagnostic_message)| {
            let mut location = Location::from_offsets(source, start, end);

            // `Location::from_offsets` clamps multiline highlights for imported
            // fixture carets. Formatter locations instead expose the parser's
            // real ending column, as RuboCop does for EOF-spanning diagnostics.
            if location.last_line != location.line {
                let bytes = &source.as_bytes()[..end];
                let line_start = bytes
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map_or(0, |newline| newline + 1);
                location.last_column = String::from_utf8_lossy(&bytes[line_start..])
                    .chars()
                    .count()
                    .try_into()
                    .unwrap_or(u32::MAX);
            } else if start == end {
                // Parser's empty range has start column one past last column.
                location.last_column = location.column;
            }

            let message = format!(
                "{}\n(Using Ruby {} parser; configure using `TargetRubyVersion` parameter, under `AllCops`)",
                diagnostic_message,
                ruby_version(target_ruby_version)
            );
            Offense::new("Lint/Syntax", message, Severity::Fatal, location, filename)
        })
        .collect()
}

fn is_rubocop_syntax_diagnostic(message: &str) -> bool {
    if message.contains(", ignoring it") {
        return false;
    }

    // Prism performs context/semantic validation that RuboCop's parser frontend
    // deliberately leaves to Ruby runtime or individual cops. This matters for
    // evaluated templates (top-level `yield`) and isolated cop-spec snippets.
    if matches!(
        message,
        "Invalid yield"
            | "Invalid break"
            | "Invalid next"
            | "Invalid redo"
            | "Invalid retry without rescue"
            | "unexpected `else` in `begin` block; else without rescue is useless"
    ) {
        return false;
    }
    if message.starts_with('_') && message.contains(" is reserved for numbered parameters") {
        return false;
    }
    if message.starts_with("'it' is not allowed when an ordinary parameter is defined") {
        return false;
    }
    if message.contains("unterminated heredoc; can't find string \"\"") {
        return false;
    }

    true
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
