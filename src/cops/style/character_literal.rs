use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Location, Offense, Severity};
use ruby_prism::Visit;

const MSG: &str = "Do not use the character literal - use string literal instead.";

#[derive(Default)]
pub struct CharacterLiteral;

impl CharacterLiteral {
    pub fn new() -> Self {
        Self
    }
}

impl Cop for CharacterLiteral {
    fn name(&self) -> &'static str {
        "Style/CharacterLiteral"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut offenses = Vec::new();
        let source = ctx.source;
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut ignored_ranges = IgnoredRangeVisitor::collect(node, source);
        ignored_ranges.sort_unstable_by_key(|range| range.0);
        let mut ignored_idx = 0;

        while i < len {
            while ignored_idx < ignored_ranges.len() && ignored_ranges[ignored_idx].1 <= i {
                ignored_idx += 1;
            }
            if ignored_idx < ignored_ranges.len() {
                let (start, end) = ignored_ranges[ignored_idx];
                if i >= start && i < end {
                    i = end;
                    continue;
                }
            }

            match bytes[i] {
                // Skip single-line comments
                b'#' => {
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                // Skip regular string literals
                b'\'' | b'"' => {
                    let quote = bytes[i];
                    i += 1;
                    while i < len {
                        if bytes[i] == b'\\' {
                            i += 2;
                        } else if bytes[i] == quote {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                }
                // Skip heredoc, percent literals etc.
                b'%' if i + 1 < len => {
                    // Skip %w, %W, %i, %I, %q, %Q, %r, %x literals
                    let next = bytes[i + 1];
                    if next.is_ascii_alphabetic()
                        || next == b'{'
                        || next == b'('
                        || next == b'['
                        || next == b'|'
                    {
                        // Find the delimiter
                        let delim_idx = if next.is_ascii_alphabetic() {
                            i + 2
                        } else {
                            i + 1
                        };
                        if delim_idx < len {
                            let open = bytes[delim_idx];
                            let close = match open {
                                b'{' => b'}',
                                b'(' => b')',
                                b'[' => b']',
                                b'<' => b'>',
                                _ => open,
                            };
                            i = delim_idx + 1;
                            let mut depth = 1usize;
                            while i < len {
                                if bytes[i] == b'\\' {
                                    i += 2;
                                } else if bytes[i] == open && open != close {
                                    depth += 1;
                                    i += 1;
                                } else if bytes[i] == close {
                                    depth -= 1;
                                    i += 1;
                                    if depth == 0 {
                                        break;
                                    }
                                } else {
                                    i += 1;
                                }
                            }
                        } else {
                            i += 1;
                        }
                    } else {
                        i += 1;
                    }
                }
                b'?' => {
                    // Check if this is a character literal
                    // Must NOT be preceded by alphanumeric/_ (operator or method end)
                    let preceded_by_ident = i > 0 && {
                        let prev = bytes[i - 1];
                        prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$'
                    };
                    if preceded_by_ident {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    i += 1;
                    if i >= len {
                        break;
                    }
                    if bytes[i].is_ascii_whitespace() {
                        i += 1;
                        continue;
                    }
                    if bytes[i] == b'\\' {
                        // Escape sequence
                        i += 1;
                        if i >= len {
                            break;
                        }
                        match bytes[i] {
                            b'C' | b'M' => {
                                // Control/meta: ?\C-x ?\M-x — not an offense, skip
                                while i < len
                                    && bytes[i] != b' '
                                    && bytes[i] != b'\n'
                                    && bytes[i] != b')'
                                    && bytes[i] != b','
                                    && bytes[i] != b';'
                                    && bytes[i] != b'\t'
                                {
                                    i += 1;
                                }
                                continue;
                            }
                            _ => {
                                i += 1; // skip the escaped char
                                // ?\n = 3 chars, qualifies
                                let literal_len = i - start;
                                if literal_len >= 2 && literal_len <= 3 {
                                    let loc = Location::from_offsets(source, start, i);
                                    // Escaped char literal: use double quotes, keep backslash
                                    let esc_char = bytes[i - 1] as char;
                                    let replacement = format!("\"\\{}\"", esc_char);
                                    let correction = Correction::replace(start, i, replacement);
                                    offenses.push(
                                        Offense::new(
                                            self.name(),
                                            MSG,
                                            self.severity(),
                                            loc,
                                            ctx.filename,
                                        )
                                        .with_correction(correction),
                                    );
                                }
                            }
                        }
                    } else {
                        // Single normal character like ?x
                        i += 1;
                        let literal_len = i - start;
                        if literal_len == 2 {
                            let loc = Location::from_offsets(source, start, i);
                            let ch = bytes[i - 1] as char;
                            // Use single quotes unless the char is a single-quote (use double)
                            let replacement = if ch == '\'' {
                                format!("\"{}\"", ch)
                            } else {
                                format!("'{}'", ch)
                            };
                            let correction = Correction::replace(start, i, replacement);
                            offenses.push(
                                Offense::new(self.name(), MSG, self.severity(), loc, ctx.filename)
                                    .with_correction(correction),
                            );
                        }
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }

        offenses
    }
}

#[derive(Default)]
struct IgnoredRangeVisitor<'a> {
    source: &'a str,
    ranges: Vec<(usize, usize)>,
}

impl<'a> IgnoredRangeVisitor<'a> {
    fn collect(node: &ruby_prism::ProgramNode, source: &'a str) -> Vec<(usize, usize)> {
        let mut visitor = Self {
            source,
            ranges: Vec::new(),
        };
        visitor.visit_program_node(node);
        visitor.ranges
    }

    fn push_range(&mut self, start: usize, end: usize) {
        if start >= end || end > self.source.len() {
            return;
        }
        let text = &self.source[start..end];
        if text.starts_with('?') && text.len() <= 3 {
            return;
        }
        self.ranges.push((start, end));
    }

    fn push_location(&mut self, loc: ruby_prism::Location) {
        self.push_range(loc.start_offset(), loc.end_offset());
    }

    fn push_delimited_string(
        &mut self,
        loc: ruby_prism::Location,
        opening: Option<ruby_prism::Location>,
        closing: Option<ruby_prism::Location>,
    ) {
        match (opening, closing) {
            (Some(open), Some(close)) => self.push_range(open.start_offset(), close.end_offset()),
            _ => self.push_location(loc),
        }
    }
}

impl Visit<'_> for IgnoredRangeVisitor<'_> {
    fn visit_string_node(&mut self, node: &ruby_prism::StringNode) {
        self.push_delimited_string(node.location(), node.opening_loc(), node.closing_loc());
    }

    fn visit_interpolated_string_node(&mut self, node: &ruby_prism::InterpolatedStringNode) {
        ruby_prism::visit_interpolated_string_node(self, node);
    }

    fn visit_x_string_node(&mut self, node: &ruby_prism::XStringNode) {
        self.push_delimited_string(
            node.location(),
            Some(node.opening_loc()),
            Some(node.closing_loc()),
        );
    }

    fn visit_interpolated_x_string_node(&mut self, node: &ruby_prism::InterpolatedXStringNode) {
        ruby_prism::visit_interpolated_x_string_node(self, node);
    }

    fn visit_regular_expression_node(&mut self, node: &ruby_prism::RegularExpressionNode) {
        self.push_location(node.location());
    }

    fn visit_interpolated_regular_expression_node(
        &mut self,
        node: &ruby_prism::InterpolatedRegularExpressionNode,
    ) {
        self.push_location(node.location());
    }
}

crate::register_cop!("Style/CharacterLiteral", |_cfg| Some(Box::new(
    CharacterLiteral::new()
)));
