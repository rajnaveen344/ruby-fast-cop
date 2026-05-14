//! Metrics/MethodLength cop

use crate::cops::{CheckContext, Cop};
use crate::helpers::allowed_methods::is_method_allowed;
use crate::helpers::code_length::{count_body_lines, find_end_of_first_line, line_number_at};
use crate::offense::{Offense, Severity};
use ruby_prism::{Node, Visit};

pub struct MethodLength {
    max: usize,
    count_comments: bool,
    count_as_one: Vec<String>,
    allowed_methods: Vec<String>,
    allowed_patterns: Vec<String>,
}

impl MethodLength {
    pub fn new(max: usize) -> Self {
        Self {
            max,
            count_comments: false,
            count_as_one: Vec::new(),
            allowed_methods: Vec::new(),
            allowed_patterns: Vec::new(),
        }
    }

    pub fn with_config(
        max: usize,
        count_comments: bool,
        count_as_one: Vec<String>,
        allowed_methods: Vec<String>,
        allowed_patterns: Vec<String>,
    ) -> Self {
        Self {
            max,
            count_comments,
            count_as_one,
            allowed_methods,
            allowed_patterns,
        }
    }

    fn count_body(&self, ctx: &CheckContext, body_start: usize, body_end: usize) -> usize {
        let lines: Vec<&str> = ctx.source.lines().collect();
        count_body_lines(
            &lines,
            body_start,
            body_end,
            self.count_comments,
            &self.count_as_one,
            &[],
        )
    }

    fn count_def_body(
        &self,
        ctx: &CheckContext,
        body_start: usize,
        body_end: usize,
        body: Option<Node>,
    ) -> usize {
        let body_end = if body_contains_heredoc(body, ctx.source) {
            trim_trailing_closing_keywords(ctx.source, body_start, body_end)
        } else {
            body_end
        };
        self.count_body(ctx, body_start, body_end)
    }

    fn check_def_body(
        &self,
        ctx: &CheckContext,
        method_name: &str,
        start_offset: usize,
        end_offset: usize,
        body_start_offset: Option<usize>,
        body: Option<Node>,
    ) -> Option<Offense> {
        if is_method_allowed(
            &self.allowed_methods,
            &self.allowed_patterns,
            method_name,
            None,
        ) {
            return None;
        }
        let start_line = line_number_at(ctx.source, start_offset);
        let end_line = line_number_at(ctx.source, end_offset);
        if end_line <= start_line {
            return None;
        }

        let body_start =
            body_start_offset.map_or(start_line + 1, |o| line_number_at(ctx.source, o));
        let line_count = self.count_def_body(ctx, body_start, end_line, body);
        if line_count <= self.max {
            return None;
        }

        Some(ctx.offense_with_range(
            "Metrics/MethodLength",
            &format!("Method has too many lines. [{}/{}]", line_count, self.max),
            self.severity(),
            start_offset,
            find_end_of_first_line(ctx.source, start_offset),
        ))
    }
}

impl Cop for MethodLength {
    fn name(&self) -> &'static str {
        "Metrics/MethodLength"
    }
    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_def(&self, node: &ruby_prism::DefNode, ctx: &CheckContext) -> Vec<Offense> {
        let loc = node.location();
        let body = node.body();
        let body_start = body
            .as_ref()
            .map(|b| b.location().start_offset())
            .unwrap_or(loc.start_offset());
        self.check_def_body(
            ctx,
            &node_name!(node),
            loc.start_offset(),
            loc.end_offset(),
            Some(body_start),
            body,
        )
        .into_iter()
        .collect()
    }

    fn check_call(&self, node: &ruby_prism::CallNode, ctx: &CheckContext) -> Vec<Offense> {
        if node_name!(node) != "define_method" {
            return vec![];
        }
        let block_node = match node.block() {
            Some(ruby_prism::Node::BlockNode { .. }) => {
                node.block().unwrap().as_block_node().unwrap()
            }
            _ => return vec![],
        };

        let defined_name = node
            .arguments()
            .and_then(|args| {
                args.arguments()
                    .iter()
                    .next()
                    .and_then(|a| a.as_symbol_node())
                    .map(|sym| String::from_utf8_lossy(sym.unescaped().as_ref()).to_string())
            })
            .unwrap_or_default();

        if !defined_name.is_empty()
            && is_method_allowed(
                &self.allowed_methods,
                &self.allowed_patterns,
                &defined_name,
                None,
            )
        {
            return vec![];
        }

        let block_loc = block_node.location();
        let start_line = line_number_at(ctx.source, block_loc.start_offset());
        let end_line = line_number_at(ctx.source, block_loc.end_offset());
        if end_line <= start_line {
            return vec![];
        }

        let line_count = self.count_body(ctx, start_line + 1, end_line);
        if line_count <= self.max {
            return vec![];
        }

        let start = node.location().start_offset();
        vec![ctx.offense_with_range(
            self.name(),
            &format!("Method has too many lines. [{}/{}]", line_count, self.max),
            self.severity(),
            start,
            find_end_of_first_line(ctx.source, start),
        )]
    }
}

fn body_contains_heredoc(body: Option<Node>, source: &str) -> bool {
    let Some(body) = body else {
        return false;
    };
    let mut visitor = HeredocVisitor {
        source,
        found: false,
    };
    visitor.visit(&body);
    visitor.found
}

struct HeredocVisitor<'a> {
    source: &'a str,
    found: bool,
}

impl HeredocVisitor<'_> {
    fn check_locs(
        &mut self,
        opening_loc: Option<ruby_prism::Location>,
        closing_loc: Option<ruby_prism::Location>,
    ) {
        if self.found {
            return;
        }
        let (Some(open), Some(_close)) = (opening_loc, closing_loc) else {
            return;
        };
        let start = open.start_offset();
        let end = open.end_offset();
        if start <= self.source.len()
            && end <= self.source.len()
            && self.source[start..end].starts_with("<<")
        {
            self.found = true;
        }
    }
}

impl Visit<'_> for HeredocVisitor<'_> {
    fn visit_string_node(&mut self, node: &ruby_prism::StringNode) {
        self.check_locs(node.opening_loc(), node.closing_loc());
    }

    fn visit_interpolated_string_node(&mut self, node: &ruby_prism::InterpolatedStringNode) {
        self.check_locs(node.opening_loc(), node.closing_loc());
        ruby_prism::visit_interpolated_string_node(self, node);
    }

    fn visit_x_string_node(&mut self, node: &ruby_prism::XStringNode) {
        self.check_locs(Some(node.opening_loc()), Some(node.closing_loc()));
    }

    fn visit_interpolated_x_string_node(&mut self, node: &ruby_prism::InterpolatedXStringNode) {
        self.check_locs(Some(node.opening_loc()), Some(node.closing_loc()));
        ruby_prism::visit_interpolated_x_string_node(self, node);
    }
}

fn trim_trailing_closing_keywords(source: &str, body_start: usize, mut body_end: usize) -> usize {
    let lines: Vec<&str> = source.lines().collect();
    while body_end > body_start {
        let Some(line) = lines.get(body_end - 1) else {
            break;
        };
        match line.trim() {
            "end" | ")" | "]" | "}" => body_end -= 1,
            _ => break,
        }
    }
    body_end
}

#[derive(serde::Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct MethodLengthCfg {
    max: usize,
    count_comments: bool,
    #[serde(deserialize_with = "super::seq_or_empty")]
    count_as_one: Vec<String>,
    allowed_methods: Vec<String>,
    ignored_methods: Vec<String>,
    excluded_methods: Vec<String>,
    allowed_patterns: Vec<String>,
    ignored_patterns: Vec<String>,
}

impl Default for MethodLengthCfg {
    fn default() -> Self {
        Self {
            max: 10,
            count_comments: false,
            count_as_one: Vec::new(),
            allowed_methods: Vec::new(),
            ignored_methods: Vec::new(),
            excluded_methods: Vec::new(),
            allowed_patterns: Vec::new(),
            ignored_patterns: Vec::new(),
        }
    }
}

crate::register_cop!("Metrics/MethodLength", |cfg| {
    let c: MethodLengthCfg = cfg.typed("Metrics/MethodLength");
    let mut allowed_methods = c.allowed_methods;
    allowed_methods.extend(c.ignored_methods);
    allowed_methods.extend(c.excluded_methods);
    let mut allowed_patterns = c.allowed_patterns;
    allowed_patterns.extend(c.ignored_patterns);
    Some(Box::new(MethodLength::with_config(
        c.max,
        c.count_comments,
        c.count_as_one,
        allowed_methods,
        allowed_patterns,
    )))
});
