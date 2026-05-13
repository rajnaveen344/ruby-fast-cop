//! Layout/SpaceAfterComma - Checks for missing space after comma.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/layout/space_after_comma.rb

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Location, Offense, Severity};
use ruby_prism::Visit;

pub struct SpaceAfterComma {
    /// When true, a comma followed by `}` should still be flagged
    /// (because SpaceInsideBlockBraces expects a space before `}`)
    space_inside_braces_is_space: bool,
}

impl SpaceAfterComma {
    pub fn new() -> Self {
        // RuboCop defaults SpaceInsideHashLiteralBraces.EnforcedStyle to 'space',
        // meaning comma-before-} should be flagged by default.
        Self {
            space_inside_braces_is_space: true,
        }
    }

    pub fn with_config(space_inside_braces_is_space: bool) -> Self {
        Self {
            space_inside_braces_is_space,
        }
    }
}

impl Cop for SpaceAfterComma {
    fn name(&self) -> &'static str {
        "Layout/SpaceAfterComma"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, _node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut offenses = Vec::new();
        let source = ctx.source;
        let bytes = source.as_bytes();
        let opaque_ranges = collect_opaque_ranges(ctx);

        for (i, byte) in bytes.iter().enumerate() {
            if *byte != b',' || is_opaque_offset(&opaque_ranges, i) {
                continue;
            }

            let next = match bytes.get(i + 1) {
                Some(next) => *next,
                None => continue,
            };

            if matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b')' | b']' | b'|') {
                continue;
            }

            if next == b'}' && !self.space_inside_braces_is_space {
                continue;
            }

            offenses.push(
                Offense::new(
                    self.name(),
                    "Space missing after comma.",
                    self.severity(),
                    Location::from_offsets(source, i, i + 1),
                    ctx.filename,
                )
                .with_correction(Correction::insert(i + 1, " ")),
            );
        }

        offenses
    }
}

fn collect_opaque_ranges(ctx: &CheckContext) -> Vec<(usize, usize)> {
    let parsed = ruby_prism::parse(ctx.source.as_bytes());
    let mut collector = OpaqueRangeCollector { ranges: Vec::new() };
    collector.visit(&parsed.node());
    for comment in parsed.comments() {
        let loc = comment.location();
        collector.push(loc.start_offset(), loc.end_offset());
    }
    if let Some(loc) = parsed.data_loc() {
        collector.push(loc.start_offset(), loc.end_offset());
    }
    collector.ranges.sort_unstable();
    collector.ranges
}

struct OpaqueRangeCollector {
    ranges: Vec<(usize, usize)>,
}

impl OpaqueRangeCollector {
    fn push(&mut self, start: usize, end: usize) {
        if end > start {
            self.ranges.push((start, end));
        }
    }

    fn push_content_range(
        &mut self,
        opening: Option<ruby_prism::Location>,
        closing: Option<ruby_prism::Location>,
        full: ruby_prism::Location,
    ) {
        let start = opening.map_or(full.start_offset(), |loc| loc.end_offset());
        let end = closing.map_or(full.end_offset(), |loc| loc.start_offset());
        self.push(start, end);
    }
}

impl Visit<'_> for OpaqueRangeCollector {
    fn visit_string_node(&mut self, node: &ruby_prism::StringNode) {
        let loc = node.content_loc();
        self.push(loc.start_offset(), loc.end_offset());
        ruby_prism::visit_string_node(self, node);
    }

    fn visit_x_string_node(&mut self, node: &ruby_prism::XStringNode) {
        self.push_content_range(
            Some(node.opening_loc()),
            Some(node.closing_loc()),
            node.location(),
        );
        ruby_prism::visit_x_string_node(self, node);
    }

    fn visit_regular_expression_node(&mut self, node: &ruby_prism::RegularExpressionNode) {
        let loc = node.content_loc();
        self.push(loc.start_offset(), loc.end_offset());
        ruby_prism::visit_regular_expression_node(self, node);
    }

    fn visit_symbol_node(&mut self, node: &ruby_prism::SymbolNode) {
        if let Some(loc) = node.value_loc() {
            self.push(loc.start_offset(), loc.end_offset());
        }
        ruby_prism::visit_symbol_node(self, node);
    }
}

fn is_opaque_offset(ranges: &[(usize, usize)], offset: usize) -> bool {
    ranges
        .iter()
        .any(|(start, end)| offset >= *start && offset < *end)
}

crate::register_cop!("Layout/SpaceAfterComma", |cfg| {
    let space_inside_braces_is_space = cfg
        .get_cop_config("Layout/SpaceInsideHashLiteralBraces")
        .and_then(|c| c.enforced_style.as_ref())
        .map(|s| s == "space")
        .unwrap_or(true);
    Some(Box::new(SpaceAfterComma::with_config(
        space_inside_braces_is_space,
    )))
});
