//! Style/InfiniteLoop — Prefer `Kernel#loop` for infinite loops.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/style/infinite_loop.rb

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Offense, Severity};
use ruby_prism::{Node, Visit};

const MSG: &str = "Use `Kernel#loop` for infinite loops.";

#[derive(Default)]
pub struct InfiniteLoop {
    indentation_width: usize,
}

impl InfiniteLoop {
    pub fn new(indentation_width: usize) -> Self {
        Self { indentation_width }
    }
}

/// Is this node always truthy? (for `while` condition)
fn is_always_truthy(node: &Node) -> bool {
    match node {
        Node::TrueNode { .. } => true,
        Node::IntegerNode { .. } => true,
        Node::FloatNode { .. } => true,
        Node::ArrayNode { .. } => true,
        Node::HashNode { .. } => true,
        Node::StringNode { .. } => true,
        Node::InterpolatedStringNode { .. } => true,
        Node::SymbolNode { .. } => true,
        Node::RationalNode { .. } => true,
        Node::ImaginaryNode { .. } => true,
        _ => false,
    }
}

/// Is this node always falsy? (for `until` condition)
fn is_always_falsy(node: &Node) -> bool {
    matches!(node, Node::FalseNode { .. } | Node::NilNode { .. })
}

/// Collect all local variables written in a node subtree.
fn collect_written_vars(node: &Node) -> Vec<String> {
    let mut collector = VarCollector { vars: Vec::new() };
    collector.visit(node);
    collector.vars
}

struct VarCollector {
    vars: Vec<String>,
}

impl Visit<'_> for VarCollector {
    fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode) {
        let name = String::from_utf8_lossy(node.name().as_slice()).to_string();
        if !self.vars.contains(&name) {
            self.vars.push(name);
        }
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_multi_write_node(&mut self, node: &ruby_prism::MultiWriteNode) {
        for target in node.lefts().iter() {
            if let Some(lv) = target.as_local_variable_target_node() {
                let name = String::from_utf8_lossy(lv.name().as_slice()).to_string();
                if !self.vars.contains(&name) {
                    self.vars.push(name);
                }
            }
        }
        ruby_prism::visit_multi_write_node(self, node);
    }
}

/// Collect all local vars read in a subtree.
fn collect_read_vars(node: &Node) -> Vec<String> {
    let mut collector = ReadVarCollector { vars: Vec::new() };
    collector.visit(node);
    collector.vars
}

struct ReadVarCollector {
    vars: Vec<String>,
}

impl Visit<'_> for ReadVarCollector {
    fn visit_local_variable_read_node(&mut self, node: &ruby_prism::LocalVariableReadNode) {
        let name = String::from_utf8_lossy(node.name().as_slice()).to_string();
        if !self.vars.contains(&name) {
            self.vars.push(name);
        }
        ruby_prism::visit_local_variable_read_node(self, node);
    }
}

impl Cop for InfiniteLoop {
    fn name(&self) -> &'static str {
        "Style/InfiniteLoop"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut visitor = InfiniteLoopVisitor {
            ctx,
            offenses: Vec::new(),
            indentation_width: self.indentation_width,
        };
        visitor.visit(&node.as_node());
        visitor.offenses
    }
}

struct InfiniteLoopVisitor<'a> {
    ctx: &'a CheckContext<'a>,
    offenses: Vec<Offense>,
    indentation_width: usize,
}

impl<'a> InfiniteLoopVisitor<'a> {
    fn indentation_width(&self) -> usize {
        self.indentation_width
    }

    /// Build corrected source for a block-form while/until loop.
    fn correct_block_loop(&self, body_src: &str, keyword_col: usize, is_do: bool) -> String {
        let indent = " ".repeat(keyword_col);
        let inner_indent = " ".repeat(keyword_col + self.indentation_width());
        // Body lines: re-indent by removing old indent and adding new
        let mut lines: Vec<&str> = body_src.lines().collect();
        // Remove trailing empty lines at end
        while lines.last().map_or(false, |l: &&str| l.trim().is_empty()) {
            lines.pop();
        }
        // Add comments from do-keyword line if any
        let body_formatted: Vec<String> = lines
            .iter()
            .map(|line| format!("{inner_indent}{}", line.trim()))
            .collect();
        format!("loop do\n{}\n{indent}end", body_formatted.join("\n"))
    }

    /// Check if loop contains newly-introduced local vars used AFTER the loop.
    /// Returns true if converting to `loop do` would change semantics.
    /// `sibling_stmts` = all statements in the same body as the loop.
    fn would_change_semantics_in(&self, loop_node: &Node, sibling_stmts: &[Node]) -> bool {
        let loop_written = collect_written_vars(loop_node);
        if loop_written.is_empty() {
            return false;
        }

        let loop_start = loop_node.location().start_offset();
        let loop_end = loop_node.location().end_offset();

        let loop_stmt_idx = sibling_stmts.iter().position(|n| {
            n.location().start_offset() == loop_start
                || (n.location().start_offset() <= loop_start
                    && n.location().end_offset() >= loop_end)
        });

        let loop_stmt_idx = match loop_stmt_idx {
            Some(i) => i,
            None => return false,
        };

        let vars_before: Vec<String> = sibling_stmts[..loop_stmt_idx]
            .iter()
            .flat_map(|n| collect_written_vars(n))
            .collect();

        let vars_after: Vec<String> = sibling_stmts[loop_stmt_idx + 1..]
            .iter()
            .flat_map(|n| collect_read_vars(n))
            .collect();

        for var in &loop_written {
            if vars_after.contains(var) && !vars_before.contains(var) {
                return true;
            }
        }

        false
    }

    /// Check semantics using program-level statements.
    fn would_change_semantics(
        &self,
        loop_node: &Node,
        program_node: &ruby_prism::ProgramNode,
    ) -> bool {
        let stmts: Vec<Node> = program_node.statements().body().iter().collect();
        self.would_change_semantics_in(loop_node, &stmts)
    }

    /// Check semantics using a StatementsNode (e.g., def body).
    fn would_change_semantics_stmts(
        &self,
        loop_node: &Node,
        stmts_node: &ruby_prism::StatementsNode,
    ) -> bool {
        let stmts: Vec<Node> = stmts_node.body().iter().collect();
        self.would_change_semantics_in(loop_node, &stmts)
    }

    fn is_modifier_while(&self, node: &ruby_prism::WhileNode) -> bool {
        let start = node.keyword_loc().start_offset();
        let body_start = node
            .statements()
            .map(|s| s.location().start_offset())
            .unwrap_or(node.location().start_offset());
        body_start < start
    }

    fn is_modifier_until(&self, node: &ruby_prism::UntilNode) -> bool {
        let start = node.keyword_loc().start_offset();
        let body_start = node
            .statements()
            .map(|s| s.location().start_offset())
            .unwrap_or(node.location().start_offset());
        body_start < start
    }

    /// `sibling_stmts`: the enclosing body statements, if known.
    fn check_while_node_with_siblings(
        &mut self,
        node: &ruby_prism::WhileNode,
        sibling_stmts: Option<&[Node]>,
    ) {
        let cond = node.predicate();
        if !is_always_truthy(&cond) {
            return;
        }

        let keyword_loc = node.keyword_loc();
        let start = keyword_loc.start_offset();
        let end = keyword_loc.end_offset();

        let body_start = match node.statements() {
            Some(s) => s.location().start_offset(),
            None => node.location().start_offset(),
        };
        let is_modifier = body_start < start;

        if is_modifier {
            if let Some(siblings) = sibling_stmts {
                if self.would_change_semantics_in(&node.as_node(), siblings) {
                    return;
                }
            }
            let correction = build_modifier_correction(
                self.ctx.source,
                &node.as_node(),
                &node.statements(),
                start,
                end,
                self.indentation_width(),
            );
            let mut offense = self.ctx.offense_with_range(
                "Style/InfiniteLoop",
                MSG,
                Severity::Convention,
                start,
                end,
            );
            if let Some(c) = correction {
                offense = offense.with_correction(c);
            }
            self.offenses.push(offense);
            return;
        }

        if let Some(siblings) = sibling_stmts {
            if self.would_change_semantics_in(&node.as_node(), siblings) {
                return;
            }
        }

        let correction = build_block_correction(
            self.ctx.source,
            start,
            &cond,
            node.do_keyword_loc().as_ref(),
        );
        let mut offense = self.ctx.offense_with_range(
            "Style/InfiniteLoop",
            MSG,
            Severity::Convention,
            start,
            end,
        );
        if let Some(c) = correction {
            offense = offense.with_correction(c);
        }
        self.offenses.push(offense);
    }

    fn check_until_node_with_siblings(
        &mut self,
        node: &ruby_prism::UntilNode,
        sibling_stmts: Option<&[Node]>,
    ) {
        let cond = node.predicate();
        if !is_always_falsy(&cond) {
            return;
        }

        let keyword_loc = node.keyword_loc();
        let start = keyword_loc.start_offset();
        let end = keyword_loc.end_offset();

        let body_start = match node.statements() {
            Some(s) => s.location().start_offset(),
            None => node.location().start_offset(),
        };
        let is_modifier = body_start < start;

        if is_modifier {
            if let Some(siblings) = sibling_stmts {
                if self.would_change_semantics_in(&node.as_node(), siblings) {
                    return;
                }
            }
            let correction = build_modifier_correction(
                self.ctx.source,
                &node.as_node(),
                &node.statements(),
                start,
                end,
                self.indentation_width(),
            );
            let mut offense = self.ctx.offense_with_range(
                "Style/InfiniteLoop",
                MSG,
                Severity::Convention,
                start,
                end,
            );
            if let Some(c) = correction {
                offense = offense.with_correction(c);
            }
            self.offenses.push(offense);
            return;
        }

        if let Some(siblings) = sibling_stmts {
            if self.would_change_semantics_in(&node.as_node(), siblings) {
                return;
            }
        }

        let correction = build_block_correction(
            self.ctx.source,
            start,
            &cond,
            node.do_keyword_loc().as_ref(),
        );
        let mut offense = self.ctx.offense_with_range(
            "Style/InfiniteLoop",
            MSG,
            Severity::Convention,
            start,
            end,
        );
        if let Some(c) = correction {
            offense = offense.with_correction(c);
        }
        self.offenses.push(offense);
    }
}

/// Replace `while COND [do]` (or `until COND [do]`) with `loop do`.
fn build_block_correction(
    source: &str,
    keyword_start: usize,
    cond: &Node,
    do_kw: Option<&ruby_prism::Location>,
) -> Option<Correction> {
    let cond_end = cond.location().end_offset();
    let end = match do_kw {
        Some(d) => d.end_offset(),
        None => cond_end,
    };
    let _ = source;
    Some(Correction::replace(keyword_start, end, "loop do"))
}

/// `body WHILE/UNTIL literal` → `loop { body }` for single-line single-stmt;
/// `begin..end WHILE/UNTIL literal` (postloop) → `loop do <stmts> end`;
/// multiline body → `loop do <body> end` (preserve indent).
fn build_modifier_correction(
    source: &str,
    node: &Node,
    stmts: &Option<ruby_prism::StatementsNode>,
    _kw_start: usize,
    _kw_end: usize,
    indent_width: usize,
) -> Option<Correction> {
    let body = stmts.as_ref()?;
    let body_items: Vec<Node> = body.body().iter().collect();
    let body_loc = body.location();
    let bs = body_loc.start_offset();
    let node_end = node.location().end_offset();

    // Postloop `begin..end while/until literal` → block form
    if body_items.len() == 1 {
        if let Some(bg) = body_items[0].as_begin_node() {
            // Get inner statements, end of begin keyword, end of `end` keyword
            let begin_kw = bg.begin_keyword_loc()?;
            let end_kw = bg.end_keyword_loc()?;
            // Replace `begin...end while X` with `loop do...end`
            // Use begin_kw range → end_kw end as bounds (everything from begin to end keyword).
            let r_start = begin_kw.start_offset();
            let r_end = end_kw.end_offset();
            // Copy source between begin and end (the body), plus `loop do` prefix and `end` suffix.
            let body_src = &source[begin_kw.end_offset()..end_kw.start_offset()];
            let new = format!("loop do{}end", body_src);
            return Some(Correction {
                edits: vec![
                    crate::offense::Edit {
                        start_offset: r_start,
                        end_offset: r_end,
                        replacement: new,
                    },
                    // Then delete from end_kw.end → node_end (the ` while X` part)
                    crate::offense::Edit {
                        start_offset: end_kw.end_offset(),
                        end_offset: node_end,
                        replacement: "".to_string(),
                    },
                ],
            });
        }
    }

    let body_src = &source[bs..body_loc.end_offset()];
    if body_src.contains('\n') {
        // Multiline modifier: `body\n... while/until LITERAL`
        // RuboCop: body.source.gsub(/^/, indentation(node)) — prepend indent_width spaces to each line.
        // node indentation = leading whitespace at start of node line.
        let line_start = {
            let mut p = bs;
            while p > 0 && source.as_bytes()[p - 1] != b'\n' {
                p -= 1;
            }
            p
        };
        let leading = &source[line_start..bs];
        let node_col = leading.len() - leading.trim_start_matches(' ').len();
        let outer_indent = " ".repeat(node_col);
        let body_indent = " ".repeat(node_col + indent_width);
        // Prepend body_indent to each line of body_src (RuboCop gsub(/^/, indentation(node)))
        let indented_body: String = body_src
            .lines()
            .map(|line| format!("{body_indent}{line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let replacement = format!("loop do\n{indented_body}\n{outer_indent}end");
        return Some(Correction::replace(bs, node_end, &replacement));
    }
    Some(Correction::replace(
        bs,
        node_end,
        &format!("loop {{ {} }}", body_src.trim()),
    ))
}

impl<'a> InfiniteLoopVisitor<'a> {
    /// Process a statement list, checking while/until with sibling context.
    fn process_stmts(&mut self, stmts_body: Vec<Node>) {
        for stmt in &stmts_body {
            match stmt {
                Node::WhileNode { .. } => {
                    let wn = stmt.as_while_node().unwrap();
                    self.check_while_node_with_siblings(&wn, Some(&stmts_body));
                    // Recurse into body
                    if let Some(body) = wn.statements() {
                        self.visit(&body.as_node());
                    }
                    // Visit condition
                    self.visit(&wn.predicate());
                }
                Node::UntilNode { .. } => {
                    let un = stmt.as_until_node().unwrap();
                    self.check_until_node_with_siblings(&un, Some(&stmts_body));
                    if let Some(body) = un.statements() {
                        self.visit(&body.as_node());
                    }
                    self.visit(&un.predicate());
                }
                _ => {
                    self.visit(stmt);
                }
            }
        }
    }
}

impl<'a> Visit<'_> for InfiniteLoopVisitor<'a> {
    fn visit_while_node(&mut self, node: &ruby_prism::WhileNode) {
        // Called for nested while nodes not at statement-list level (e.g. inside if branches)
        // No sibling context available → don't check semantics (conservative: no offense if unsure)
        self.check_while_node_with_siblings(node, None);
        ruby_prism::visit_while_node(self, node);
    }

    fn visit_until_node(&mut self, node: &ruby_prism::UntilNode) {
        self.check_until_node_with_siblings(node, None);
        ruby_prism::visit_until_node(self, node);
    }

    fn visit_program_node(&mut self, node: &ruby_prism::ProgramNode) {
        let stmts: Vec<Node> = node.statements().body().iter().collect();
        self.process_stmts(stmts);
    }

    fn visit_def_node(&mut self, node: &ruby_prism::DefNode) {
        // Process def body with sibling context
        if let Some(body) = node.body() {
            if let Some(stmts_node) = body.as_statements_node() {
                let stmts: Vec<Node> = stmts_node.body().iter().collect();
                self.process_stmts(stmts);
            } else {
                self.visit(&body);
            }
        }
    }

    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode) {
        if let Some(body) = node.body() {
            if let Some(stmts_node) = body.as_statements_node() {
                let stmts: Vec<Node> = stmts_node.body().iter().collect();
                self.process_stmts(stmts);
            } else {
                self.visit(&body);
            }
        }
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode) {
        if let Some(body) = node.body() {
            if let Some(stmts_node) = body.as_statements_node() {
                let stmts: Vec<Node> = stmts_node.body().iter().collect();
                self.process_stmts(stmts);
            } else {
                self.visit(&body);
            }
        }
    }

    fn visit_block_node(&mut self, node: &ruby_prism::BlockNode) {
        if let Some(body) = node.body() {
            if let Some(stmts_node) = body.as_statements_node() {
                let stmts: Vec<Node> = stmts_node.body().iter().collect();
                self.process_stmts(stmts);
            } else {
                self.visit(&body);
            }
        }
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Cfg {}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct LayoutCfg {
    #[serde(rename = "Width")]
    width: Option<u64>,
}

crate::register_cop!("Style/InfiniteLoop", |cfg| {
    let layout_cfg = cfg.get_cop_config("Layout/IndentationWidth");
    let indentation_width = layout_cfg
        .and_then(|c| c.raw.get("Width"))
        .and_then(|v| v.as_i64())
        .unwrap_or(2) as usize;
    Some(Box::new(InfiniteLoop::new(indentation_width)))
});
