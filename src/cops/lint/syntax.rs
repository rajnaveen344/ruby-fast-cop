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
        target_version_syntax_errors(node, ctx.source, ctx.filename, ctx.target_ruby_version)
    }
}

pub(crate) fn source_encoding_offense(filename: &str, message: String) -> Offense {
    Offense::new(
        "Lint/Syntax",
        message,
        Severity::Fatal,
        Location {
            line: 1,
            column: 0,
            last_line: 1,
            last_column: 0,
            length: 0,
            start_byte: 0,
            end_byte: 0,
        },
        filename,
    )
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

    let offenses = diagnostics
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
        .collect::<Vec<_>>();
    if !offenses.is_empty() {
        return offenses;
    }

    let node = result.node();
    let Some(program) = node.as_program_node() else {
        return vec![];
    };
    target_version_syntax_errors(&program, source, filename, target_ruby_version)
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
            | "Invalid return in class/module body"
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

#[derive(Debug)]
struct VersionSyntaxError {
    token: &'static str,
    start: usize,
    end: usize,
}

fn target_version_syntax_errors(
    node: &ruby_prism::ProgramNode,
    source: &str,
    filename: &str,
    target_ruby_version: f64,
) -> Vec<Offense> {
    let mut errors = Vec::new();

    ast::walk(&node.as_node(), |node, ancestors| {
        let location = node.location();
        let start = location.start_offset();
        let end = location.end_offset();

        match node {
            Node::RequiredKeywordParameterNode { .. } if target_ruby_version < 2.1 => {
                let (start, end) = following_byte(source, end, b')').unwrap_or((end, end));
                errors.push(VersionSyntaxError {
                    token: "tRPAREN",
                    start,
                    end,
                });
            }
            Node::RationalNode { .. } | Node::ImaginaryNode { .. } if target_ruby_version < 2.1 => {
                let suffix = end.saturating_sub(1);
                errors.push(VersionSyntaxError {
                    token: "tIDENTIFIER",
                    start: suffix,
                    end,
                });
            }
            Node::SymbolNode { .. }
                if target_ruby_version < 2.2
                    && source
                        .as_bytes()
                        .get(start)
                        .is_some_and(|byte| matches!(byte, b'\'' | b'"'))
                    && source.as_bytes().get(end.saturating_sub(1)) == Some(&b':') =>
            {
                errors.push(VersionSyntaxError {
                    token: "tCOLON",
                    start: end - 1,
                    end,
                });
            }
            Node::CallNode { .. } if target_ruby_version < 2.3 => {
                let call = node.as_call_node().unwrap();
                if let Some(operator) = call.call_operator_loc()
                    && operator.as_slice() == b"&."
                {
                    errors.push(VersionSyntaxError {
                        token: "error",
                        start: operator.start_offset(),
                        end: operator.end_offset(),
                    });
                }
            }
            Node::StringNode { .. } if target_ruby_version < 2.3 => {
                let string = node.as_string_node().unwrap();
                if let Some(opening) = string.opening_loc()
                    && opening.as_slice().starts_with(b"<<~")
                {
                    errors.push(VersionSyntaxError {
                        token: "tLSHFT",
                        start: opening.start_offset(),
                        end: opening.start_offset() + 2,
                    });
                }
            }
            Node::InterpolatedStringNode { .. } if target_ruby_version < 2.3 => {
                let string = node.as_interpolated_string_node().unwrap();
                if let Some(opening) = string.opening_loc()
                    && opening.as_slice().starts_with(b"<<~")
                {
                    errors.push(VersionSyntaxError {
                        token: "tLSHFT",
                        start: opening.start_offset(),
                        end: opening.start_offset() + 2,
                    });
                }
            }
            Node::BeginNode { .. } => {
                let begin = node.as_begin_node().unwrap();
                let Some(rescue) = begin.rescue_clause() else {
                    return;
                };
                let in_block = ancestors
                    .iter()
                    .rev()
                    .take_while(|ancestor| {
                        !matches!(
                            ancestor,
                            Node::DefNode { .. } | Node::ClassNode { .. } | Node::ModuleNode { .. }
                        )
                    })
                    .find_map(|ancestor| {
                        if matches!(ancestor, Node::BlockNode { .. }) {
                            Some(2.5)
                        } else if matches!(ancestor, Node::LambdaNode { .. }) {
                            Some(2.6)
                        } else {
                            None
                        }
                    });
                if in_block.is_some_and(|minimum| target_ruby_version < minimum) {
                    let keyword = rescue.keyword_loc();
                    errors.push(VersionSyntaxError {
                        token: "kRESCUE",
                        start: keyword.start_offset(),
                        end: keyword.end_offset(),
                    });
                }
            }
            Node::RangeNode { .. } => {
                let range = node.as_range_node().unwrap();
                let operator = range.operator_loc();
                if range.right().is_none() && target_ruby_version < 2.6 {
                    errors.push(VersionSyntaxError {
                        token: "$end",
                        start: operator.end_offset(),
                        end: operator.end_offset(),
                    });
                } else if range.left().is_none() && target_ruby_version < 2.7 {
                    errors.push(VersionSyntaxError {
                        token: if range.is_exclude_end() {
                            "tDOT3"
                        } else {
                            "tDOT2"
                        },
                        start: operator.start_offset(),
                        end: operator.end_offset(),
                    });
                }
            }
            Node::ForwardingParameterNode { .. } if target_ruby_version < 2.7 => {
                errors.push(VersionSyntaxError {
                    token: "tDOT3",
                    start,
                    end,
                });
            }
            Node::CaseMatchNode { .. } if target_ruby_version < 2.7 => {
                let case_match = node.as_case_match_node().unwrap();
                if let Some(condition) = case_match.conditions().iter().next()
                    && let Some(in_node) = condition.as_in_node()
                {
                    let keyword = in_node.in_loc();
                    errors.push(VersionSyntaxError {
                        token: "kIN",
                        start: keyword.start_offset(),
                        end: keyword.end_offset(),
                    });
                }
            }
            Node::DefNode { .. } if target_ruby_version < 3.0 => {
                let def = node.as_def_node().unwrap();
                if let Some(equal) = def.equal_loc() {
                    errors.push(VersionSyntaxError {
                        token: "tEQL",
                        start: equal.start_offset(),
                        end: equal.end_offset(),
                    });
                }
            }
            Node::MatchRequiredNode { .. } if target_ruby_version < 3.0 => {
                let operator = node.as_match_required_node().unwrap().operator_loc();
                errors.push(VersionSyntaxError {
                    token: "tASSOC",
                    start: operator.start_offset(),
                    end: operator.end_offset(),
                });
            }
            Node::FindPatternNode { .. } if (2.7..3.0).contains(&target_ruby_version) => {
                let splat = node.as_find_pattern_node().unwrap().left().operator_loc();
                errors.push(VersionSyntaxError {
                    token: "tSTAR",
                    start: splat.start_offset(),
                    end: splat.end_offset(),
                });
            }
            Node::BlockParameterNode { .. } if target_ruby_version < 3.1 => {
                let parameter = node.as_block_parameter_node().unwrap();
                if parameter.name().is_none() {
                    let operator = parameter.operator_loc();
                    let (start, end) = following_byte(source, operator.end_offset(), b')')
                        .unwrap_or((operator.end_offset(), operator.end_offset()));
                    errors.push(VersionSyntaxError {
                        token: "tRPAREN",
                        start,
                        end,
                    });
                }
            }
            Node::BlockArgumentNode { .. } if target_ruby_version < 3.1 => {
                let argument = node.as_block_argument_node().unwrap();
                if argument.expression().is_none() {
                    let (start, end) =
                        following_byte(source, argument.operator_loc().end_offset(), b')')
                            .unwrap_or((end, end));
                    errors.push(VersionSyntaxError {
                        token: "tRPAREN",
                        start,
                        end,
                    });
                }
            }
            Node::PinnedExpressionNode { .. } if target_ruby_version < 3.1 => {
                let lparen = node.as_pinned_expression_node().unwrap().lparen_loc();
                errors.push(VersionSyntaxError {
                    token: "tLPAREN",
                    start: lparen.start_offset(),
                    end: lparen.end_offset(),
                });
            }
            Node::SplatNode { .. } if target_ruby_version < 3.2 => {
                let splat = node.as_splat_node().unwrap();
                if splat.expression().is_none()
                    && !ancestors.iter().any(|ancestor| {
                        matches!(
                            ancestor,
                            Node::FindPatternNode { .. } | Node::ArrayNode { .. }
                        )
                    })
                {
                    let (start, end) =
                        following_byte(source, splat.operator_loc().end_offset(), b')')
                            .unwrap_or((end, end));
                    errors.push(VersionSyntaxError {
                        token: "tRPAREN",
                        start,
                        end,
                    });
                }
            }
            Node::AssocSplatNode { .. } if target_ruby_version < 3.2 => {
                let splat = node.as_assoc_splat_node().unwrap();
                if splat.value().is_none() {
                    let (start, end) =
                        following_byte(source, splat.operator_loc().end_offset(), b')')
                            .unwrap_or((end, end));
                    errors.push(VersionSyntaxError {
                        token: "tRPAREN",
                        start,
                        end,
                    });
                }
            }
            Node::AndNode { .. } if target_ruby_version < 4.0 => {
                let logical = node.as_and_node().unwrap();
                let operator = logical.operator_loc();
                if source.as_bytes()
                    [logical.left().location().end_offset()..operator.start_offset()]
                    .contains(&b'\n')
                {
                    errors.push(VersionSyntaxError {
                        token: operator
                            .as_slice()
                            .eq(b"and")
                            .then_some("and")
                            .unwrap_or("&&"),
                        start: operator.start_offset(),
                        end: operator.end_offset(),
                    });
                }
            }
            Node::OrNode { .. } if target_ruby_version < 4.0 => {
                let logical = node.as_or_node().unwrap();
                let operator = logical.operator_loc();
                if source.as_bytes()
                    [logical.left().location().end_offset()..operator.start_offset()]
                    .contains(&b'\n')
                {
                    errors.push(VersionSyntaxError {
                        token: operator
                            .as_slice()
                            .eq(b"or")
                            .then_some("or")
                            .unwrap_or("||"),
                        start: operator.start_offset(),
                        end: operator.end_offset(),
                    });
                }
            }
            Node::DefNode { .. } if target_ruby_version < 4.0 => {
                let definition = node.as_def_node().unwrap();
                if definition.equal_loc().is_some()
                    && ancestors
                        .last()
                        .is_some_and(|parent| matches!(parent, Node::CallNode { .. }))
                    && let Some(argument_start) = endless_command_argument_start(&definition)
                {
                    errors.push(VersionSyntaxError {
                        token: "__ENDLESS_COMMAND_LITERAL__",
                        start: argument_start,
                        end: argument_start + 1,
                    });
                }
            }
            _ => {}
        }
    });

    errors.sort_by_key(|error| (error.start, error.end));
    errors.dedup_by_key(|error| (error.start, error.end, error.token));

    let compatibility = errors.first();
    let hash_errors = if target_ruby_version < 3.1 {
        hash_value_omission_syntax_errors(node, source, filename, target_ruby_version)
    } else {
        vec![]
    };
    if compatibility.is_none() {
        return hash_errors;
    }
    if hash_errors
        .first()
        .is_some_and(|hash| hash.location.start_byte < compatibility.unwrap().start)
    {
        return hash_errors;
    }

    let error = compatibility.unwrap();
    vec![version_syntax_offense(
        source,
        filename,
        target_ruby_version,
        error.token,
        error.start,
        error.end,
    )]
}

fn following_byte(source: &str, offset: usize, expected: u8) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut index = offset;
    while bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
    {
        index += 1;
    }
    (bytes.get(index) == Some(&expected)).then_some((index, index + 1))
}

fn endless_command_argument_start(definition: &ruby_prism::DefNode) -> Option<usize> {
    let body = definition.body()?;
    let statements = body.as_statements_node()?;
    let expression = statements.body().iter().next()?;
    let call = expression.as_call_node()?;
    if call.opening_loc().is_some() {
        return None;
    }
    call.arguments()?
        .arguments()
        .iter()
        .next()
        .map(|argument| argument.location().start_offset())
}

fn hash_value_omission_syntax_errors(
    node: &ruby_prism::ProgramNode,
    source: &str,
    filename: &str,
    target_ruby_version: f64,
) -> Vec<Offense> {
    let mut offenses = Vec::new();

    ast::walk(&node.as_node(), |node, _ancestors| match node {
        Node::HashNode { .. } => {
            if let Some(hash) = node.as_hash_node() {
                check_hash_elements(
                    hash.elements().iter().collect(),
                    source,
                    filename,
                    target_ruby_version,
                    &mut offenses,
                );
            }
        }
        Node::KeywordHashNode { .. } => {
            if let Some(hash) = node.as_keyword_hash_node() {
                check_hash_elements(
                    hash.elements().iter().collect(),
                    source,
                    filename,
                    target_ruby_version,
                    &mut offenses,
                );
            }
        }
        _ => {}
    });

    if let Some(offset) = offenses.last().map(|offense| offense.location.start_byte) {
        if has_later_method_definition(source, offset) {
            let eof = source.len();
            offenses.push(version_syntax_offense(
                source,
                filename,
                target_ruby_version,
                "$end",
                eof,
                eof,
            ));
        }
    }

    offenses
}

fn check_hash_elements(
    elements: Vec<Node>,
    source: &str,
    filename: &str,
    target_ruby_version: f64,
    offenses: &mut Vec<Offense>,
) {
    if !elements.iter().any(is_value_omission_assoc) {
        return;
    }

    for element in elements {
        let Some(assoc) = element.as_assoc_node() else {
            continue;
        };
        let Some((offset, token)) =
            next_parser_token(source, assoc.value().location().end_offset())
        else {
            continue;
        };
        offenses.push(version_syntax_offense(
            source,
            filename,
            target_ruby_version,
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

fn version_syntax_offense(
    source: &str,
    filename: &str,
    target_ruby_version: f64,
    token: &str,
    start: usize,
    end: usize,
) -> Offense {
    let diagnostic = if token == "__ENDLESS_COMMAND_LITERAL__" {
        "unexpected string literal, expecting end-of-input".to_owned()
    } else {
        format!("unexpected token {token}")
    };
    let message = format!(
        "{}\n(Using Ruby {} parser; configure using `TargetRubyVersion` parameter, under `AllCops`)",
        diagnostic,
        ruby_version(target_ruby_version)
    );
    Offense::new(
        "Lint/Syntax",
        message,
        Severity::Fatal,
        Location::from_offsets(source, start, end),
        filename,
    )
}

fn ruby_version(version: f64) -> String {
    format!("{version:.1}")
}

crate::register_cop!("Lint/Syntax", |_cfg| { Some(Box::new(Syntax::new())) });
