//! Style/BlockDelimiters cop
//!
//! Checks for uses of braces or do/end around single line or multi-line blocks.
//! Supports EnforcedStyle: line_count_based (default), semantic, braces_for_chaining, always_braces.

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Edit, Offense, Severity};
use ruby_prism::{Node, Visit};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnforcedStyle {
    LineCountBased,
    Semantic,
    BracesForChaining,
    AlwaysBraces,
}

pub struct BlockDelimiters {
    enforced_style: EnforcedStyle,
    allow_braces_on_procedural_one_liners: bool,
    braces_required_methods: Vec<String>,
    functional_methods: HashSet<String>,
    procedural_methods: HashSet<String>,
    allowed_methods: HashSet<String>,
    allowed_patterns: Vec<String>,
    // Mirrors RuboCop's `IgnoredNode#ignored_nodes` — byte ranges of blocks
    // that already received an offense. Persists across `check_and_correct_source_full`
    // iterations so adjacent-curly cases (outer `{...}` containing an inner `{...}`)
    // converge to the partial conversion that matches RuboCop's `expect_correction`
    // (which reuses the same cop instance across loop iterations).
    ignored_ranges: Mutex<HashMap<String, Vec<(usize, usize)>>>,
}

impl BlockDelimiters {
    pub fn new(enforced_style: EnforcedStyle) -> Self {
        Self {
            enforced_style,
            allow_braces_on_procedural_one_liners: false,
            braces_required_methods: Vec::new(),
            functional_methods: HashSet::new(),
            procedural_methods: HashSet::new(),
            allowed_methods: HashSet::from([
                "lambda".to_string(),
                "proc".to_string(),
                "it".to_string(),
            ]),
            allowed_patterns: Vec::new(),
            ignored_ranges: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_config(
        enforced_style: EnforcedStyle,
        allow_braces_on_procedural_one_liners: bool,
        braces_required_methods: Vec<String>,
        functional_methods: Vec<String>,
        procedural_methods: Vec<String>,
        allowed_methods: Vec<String>,
        allowed_patterns: Vec<String>,
    ) -> Self {
        Self {
            enforced_style,
            allow_braces_on_procedural_one_liners,
            braces_required_methods,
            functional_methods: functional_methods.into_iter().collect(),
            procedural_methods: procedural_methods.into_iter().collect(),
            allowed_methods: allowed_methods.into_iter().collect(),
            allowed_patterns,
            ignored_ranges: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for BlockDelimiters {
    fn default() -> Self {
        Self::new(EnforcedStyle::LineCountBased)
    }
}

// ── Visitor to collect block offenses ──

struct BlockVisitor<'a> {
    cop: &'a BlockDelimiters,
    ctx: &'a CheckContext<'a>,
    offenses: Vec<Offense>,
    /// Byte offsets of block opening_loc that should be ignored
    /// (blocks that are arguments to unparenthesized method calls)
    ignored_blocks: HashSet<usize>,
    /// Ranges (start, end) of blocks that received offenses.
    /// Descendant blocks within these ranges are skipped (RuboCop's ignore_node behavior).
    offended_ranges: Vec<(usize, usize)>,
}

impl<'a> BlockVisitor<'a> {
    fn new(cop: &'a BlockDelimiters, ctx: &'a CheckContext<'a>) -> Self {
        Self {
            cop,
            ctx,
            offenses: Vec::new(),
            ignored_blocks: HashSet::new(),
            offended_ranges: Vec::new(),
        }
    }

    fn is_braces(&self, block_open_offset: usize) -> bool {
        self.ctx.source.as_bytes().get(block_open_offset) == Some(&b'{')
    }

    fn is_multiline(&self, start_offset: usize, end_offset: usize) -> bool {
        self.ctx.source[start_offset..end_offset].contains('\n')
    }

    fn method_name_str(&self, call: &ruby_prism::CallNode) -> String {
        node_name!(call).to_string()
    }

    fn is_allowed_method(&self, name: &str) -> bool {
        self.cop.allowed_methods.contains(name)
    }

    fn matches_allowed_pattern(&self, name: &str) -> bool {
        self.cop
            .allowed_patterns
            .iter()
            .any(|pat| name.contains(pat))
    }

    fn is_braces_required_method(&self, name: &str) -> bool {
        self.cop.braces_required_methods.iter().any(|m| m == name)
    }

    /// Check if this block is inside a block that already got an offense
    /// (either earlier in the current pass, or in a prior pass).
    fn part_of_offended_block(&self, start: usize, end: usize) -> bool {
        if self
            .offended_ranges
            .iter()
            .any(|&(rs, re)| rs <= start && end <= re)
        {
            return true;
        }
        // Check persistent prior-pass ignored ranges (mirrors RuboCop's
        // `part_of_ignored_node?` across `expect_correction` iterations).
        self.cop
            .ignored_ranges
            .lock()
            .unwrap()
            .get(self.ctx.filename)
            .into_iter()
            .flatten()
            .any(|&(rs, re)| rs <= start && end <= re)
    }

    // ── on_send: collect ignored blocks ──

    fn collect_ignored_from_call(&mut self, call: &ruby_prism::CallNode) {
        if call.opening_loc().is_some() {
            return; // parenthesized
        }
        if call.is_attribute_write() {
            return;
        }
        if self.is_single_arg_operator_method(call) {
            return;
        }
        // Also skip if call has no arguments (block-only calls)
        if call.arguments().is_none() {
            return;
        }
        let arg_list: Vec<_> = if let Some(args) = call.arguments() {
            args.arguments().iter().collect()
        } else {
            return;
        };
        for arg in &arg_list {
            self.collect_blocks_from_node(arg);
        }
    }

    fn is_single_arg_operator_method(&self, call: &ruby_prism::CallNode) -> bool {
        let name = self.method_name_str(call);
        if !is_operator_method(&name) {
            return false;
        }
        if let Some(args) = call.arguments() {
            let arg_list: Vec<_> = args.arguments().iter().collect();
            if arg_list.len() == 1 {
                return matches!(&arg_list[0], Node::BlockNode { .. });
            }
        }
        false
    }

    fn collect_blocks_from_node(&mut self, node: &Node) {
        match node {
            Node::BlockNode { .. } => {
                let block = node.as_block_node().unwrap();
                self.ignored_blocks
                    .insert(block.opening_loc().start_offset());
            }
            Node::CallNode { .. } => {
                if let Some(call) = node.as_call_node() {
                    if let Some(recv) = call.receiver() {
                        self.collect_blocks_from_node(&recv);
                    }
                    if let Some(args) = call.arguments() {
                        for arg in args.arguments().iter() {
                            self.collect_blocks_from_node(&arg);
                        }
                    }
                    if let Some(block) = call.block() {
                        self.collect_blocks_from_node(&block);
                    }
                }
            }
            Node::HashNode { .. } => {
                let hash = node.as_hash_node().unwrap();
                let has_braces = hash.opening_loc().as_slice() == b"{";
                if !has_braces {
                    for child in hash.elements().iter() {
                        self.collect_blocks_from_node(&child);
                    }
                }
            }
            Node::KeywordHashNode { .. } => {
                let kh = node.as_keyword_hash_node().unwrap();
                for child in kh.elements().iter() {
                    self.collect_blocks_from_node(&child);
                }
            }
            Node::AssocNode { .. } => {
                let assoc = node.as_assoc_node().unwrap();
                self.collect_blocks_from_node(&assoc.key());
                self.collect_blocks_from_node(&assoc.value());
            }
            _ => {}
        }
    }

    // ── on_block: check block style ──

    fn check_block(&mut self, call: &ruby_prism::CallNode, block: &ruby_prism::BlockNode) {
        let open_start = block.opening_loc().start_offset();
        let block_end = block.closing_loc().end_offset();

        // Skip if inside an already-offended block
        if self.part_of_offended_block(open_start, block_end) {
            return;
        }

        // Skip if this block is "ignored" (argument to unparenthesized call)
        if self.ignored_blocks.contains(&open_start) {
            return;
        }

        let method_name = self.method_name_str(call);

        // Skip allowed methods/patterns
        if self.is_allowed_method(&method_name) || self.matches_allowed_pattern(&method_name) {
            return;
        }

        // require_do_end? -- single-line do..end with rescue that has array exception type
        // OR single-line do..end with semicolon-separated rescue
        if self.require_do_end(block) {
            return;
        }

        // BracesRequiredMethods take precedence
        if self.is_braces_required_method(&method_name) {
            let braces = self.is_braces(open_start);
            if !braces {
                let msg = format!(
                    "Brace delimiters `{{...}}` required for '{}' method.",
                    method_name
                );
                self.add_offense(call, block, &msg);
            }
            return;
        }

        if self.proper_block_style(call, block) {
            return;
        }

        let msg = self.message(call, block);
        self.add_offense(call, block, &msg);
    }

    fn require_do_end(&self, block: &ruby_prism::BlockNode) -> bool {
        let braces = self.is_braces(block.opening_loc().start_offset());
        if braces {
            return false;
        }
        let multiline = self.is_multiline(
            block.opening_loc().start_offset(),
            block.closing_loc().end_offset(),
        );
        if multiline {
            return false;
        }
        // Single-line do..end block -- check if it has rescue with array exception type
        // OR has a semicolon-separated rescue clause
        self.has_problematic_rescue(block)
    }

    fn has_problematic_rescue(&self, block: &ruby_prism::BlockNode) -> bool {
        if let Some(body) = block.body() {
            return self.node_has_problematic_rescue(&body);
        }
        false
    }

    fn node_has_problematic_rescue(&self, node: &Node) -> bool {
        match node {
            Node::BeginNode { .. } => {
                let begin = node.as_begin_node().unwrap();
                if let Some(rescue_node) = begin.rescue_clause() {
                    // Check if it's a rescue with array exception type
                    if self.rescue_has_array(&rescue_node) {
                        return true;
                    }
                    // Check for semicolon before rescue in single-line block
                    // `foo do next unless bar; rescue StandardError; end`
                    // The semicolon before rescue means changing to braces would be invalid
                    let rescue_loc = rescue_node.location();
                    let block_src =
                        &self.ctx.source[node.location().start_offset()..rescue_loc.start_offset()];
                    if block_src.contains(';') {
                        return true;
                    }
                }
                false
            }
            Node::RescueNode { .. } => self.rescue_has_array(&node.as_rescue_node().unwrap()),
            _ => false,
        }
    }

    fn rescue_has_array(&self, rescue: &ruby_prism::RescueNode) -> bool {
        let exceptions: Vec<_> = rescue.exceptions().iter().collect();
        if !exceptions.is_empty() {
            return matches!(&exceptions[0], Node::ArrayNode { .. });
        }
        false
    }

    fn proper_block_style(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
    ) -> bool {
        let open_offset = block.opening_loc().start_offset();
        let close_offset = block.closing_loc().end_offset();
        let braces = self.is_braces(open_offset);
        let multiline = self.is_multiline(open_offset, close_offset);

        match self.cop.enforced_style {
            EnforcedStyle::LineCountBased => multiline ^ braces,
            EnforcedStyle::Semantic => self.semantic_block_style(call, block, braces, multiline),
            EnforcedStyle::BracesForChaining => {
                self.braces_for_chaining_style(call, block, braces, multiline)
            }
            EnforcedStyle::AlwaysBraces => braces,
        }
    }

    fn semantic_block_style(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
        braces: bool,
        multiline: bool,
    ) -> bool {
        let method_name = self.method_name_str(call);
        if braces {
            self.cop.functional_methods.contains(&method_name)
                || self.functional_block(call, block)
                || (self.cop.allow_braces_on_procedural_one_liners && !multiline)
        } else {
            self.cop.procedural_methods.contains(&method_name)
                || !self.return_value_used(call, block)
        }
    }

    fn braces_for_chaining_style(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
        braces: bool,
        multiline: bool,
    ) -> bool {
        if multiline {
            let chained = self.is_chained(call, block);
            if chained { braces } else { !braces }
        } else {
            braces
        }
    }

    /// Check if the block is chained (`.method`, `&.method`, or `[...]` after closing)
    fn is_chained(&self, _call: &ruby_prism::CallNode, block: &ruby_prism::BlockNode) -> bool {
        crate::helpers::source::is_chained_after(self.ctx.source, block.closing_loc().end_offset())
    }

    fn functional_block(&self, call: &ruby_prism::CallNode, block: &ruby_prism::BlockNode) -> bool {
        self.return_value_used(call, block) || self.return_value_of_scope(call, block)
    }

    /// Check if the return value of the call+block is used.
    /// This checks for: assignments, being passed to another method, chaining, parenthesized args.
    fn return_value_used(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
    ) -> bool {
        // Check if chained -- chaining means the value is used
        if self.is_chained(call, block) {
            return true;
        }

        // Check the source before the outermost call start
        let call_start = self.outermost_call_start(call);
        let before = &self.ctx.source[..call_start];
        let trimmed = before.trim_end();

        // Assignment: `foo = `, `foo.bar = `, `foo += `, etc.
        if trimmed.ends_with('=') && !trimmed.ends_with("==") && !trimmed.ends_with("!=") {
            return true;
        }

        // Inside parentheses as argument: `puts (map do ... end)`
        if trimmed.ends_with('(') {
            return true;
        }

        // After the block close, check for operators or method calls
        let block_end = block.closing_loc().end_offset();
        let after = &self.ctx.source[block_end..];
        let trimmed_after = after.trim_start();

        // Operator: `+ something`, `<< something`, etc.
        if !trimmed_after.is_empty() {
            let first_char = trimmed_after.as_bytes()[0];
            if first_char == b'+'
                || first_char == b'-'
                || first_char == b'*'
                || first_char == b'/'
                || first_char == b'%'
            {
                return true;
            }
        }

        false
    }

    /// Check if the block is the return value of its scope.
    /// This checks for: conditionals, logical operators, arrays, ranges,
    /// and being the last expression in a method/block/lambda body.
    fn return_value_of_scope(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
    ) -> bool {
        let call_start = self.outermost_call_start(call);
        let block_end = block.closing_loc().end_offset();
        let before = &self.ctx.source[..call_start];
        let trimmed_before = before.trim_end();
        let after = &self.ctx.source[block_end..];
        let trimmed_after = after.trim_start();

        // Check for logical operators after block
        if trimmed_after.starts_with("||") || trimmed_after.starts_with("&&") {
            return true;
        }
        // Check for range operators
        if trimmed_after.starts_with("..") {
            return true;
        }

        // Check for being inside an array literal
        if trimmed_before.ends_with('[') {
            return true;
        }

        // Check for conditional keywords before the call
        // `if any? { |x| x }` / `return if any? { ... }` etc.
        if ends_with_keyword(trimmed_before, "if")
            || ends_with_keyword(trimmed_before, "unless")
            || ends_with_keyword(trimmed_before, "while")
            || ends_with_keyword(trimmed_before, "until")
            || ends_with_keyword(trimmed_before, "case")
            || ends_with_keyword(trimmed_before, "return")
            || ends_with_keyword(trimmed_before, "when")
            || ends_with_keyword(trimmed_before, "in")
        {
            return true;
        }

        // Check if the block is the last expression before `end` or `}`
        // (i.e., the return value of a do..end block or method body)
        // but NOT at the top level of the file
        if trimmed_after.starts_with("end") || trimmed_after.starts_with('}') {
            // Make sure this is inside an actual scope (not top level)
            // by checking that there's a corresponding `do`/`def`/`{` in the preceding context
            if self.inside_block_or_method_scope(call_start) {
                return true;
            }
        }

        false
    }

    /// Check if the given position is inside a block/method/class body (not at top level)
    fn inside_block_or_method_scope(&self, offset: usize) -> bool {
        let before = &self.ctx.source[..offset];
        // Simple heuristic: count unmatched do/def/class/module keywords vs end keywords
        // More reliable: check indentation level > 0
        let trimmed = before.trim();
        if trimmed.is_empty() {
            return false;
        }
        // Check if the current indentation suggests we're nested
        let line_start = self.ctx.line_start(offset);
        let indent = self.ctx.indentation_of(line_start);
        indent > 0
    }

    fn outermost_call_start(&self, call: &ruby_prism::CallNode) -> usize {
        if let Some(recv) = call.receiver() {
            return recv.location().start_offset();
        }
        call.location().start_offset()
    }

    fn message(&self, call: &ruby_prism::CallNode, block: &ruby_prism::BlockNode) -> String {
        let open_offset = block.opening_loc().start_offset();
        let close_offset = block.closing_loc().end_offset();
        let braces = self.is_braces(open_offset);
        let multiline = self.is_multiline(open_offset, close_offset);

        match self.cop.enforced_style {
            EnforcedStyle::LineCountBased => {
                if multiline {
                    "Avoid using `{...}` for multi-line blocks.".to_string()
                } else {
                    "Prefer `{...}` over `do...end` for single-line blocks.".to_string()
                }
            }
            EnforcedStyle::Semantic => {
                if braces {
                    "Prefer `do...end` over `{...}` for procedural blocks.".to_string()
                } else {
                    "Prefer `{...}` over `do...end` for functional blocks.".to_string()
                }
            }
            EnforcedStyle::BracesForChaining => {
                if multiline {
                    let chained = self.is_chained(call, block);
                    if chained {
                        "Prefer `{...}` over `do...end` for multi-line chained blocks.".to_string()
                    } else {
                        "Prefer `do...end` for multi-line blocks without chaining.".to_string()
                    }
                } else {
                    "Prefer `{...}` over `do...end` for single-line blocks.".to_string()
                }
            }
            EnforcedStyle::AlwaysBraces => "Prefer `{...}` over `do...end` for blocks.".to_string(),
        }
    }

    fn add_offense(
        &mut self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
        message: &str,
    ) {
        let open_loc = block.opening_loc();
        let block_start = block.location().start_offset();
        let block_end = block.closing_loc().end_offset();

        let correction = self.build_correction(call, block);

        let mut offense = self.ctx.offense_with_range(
            "Style/BlockDelimiters",
            message,
            Severity::Convention,
            open_loc.start_offset(),
            open_loc.end_offset(),
        );
        if let Some(c) = correction {
            offense = offense.with_correction(c);
        }
        self.offenses.push(offense);

        // Mark this block range so descendant blocks are skipped (this pass).
        self.offended_ranges.push((block_start, block_end));
        // Also persist for subsequent multi-pass iterations.
        self.cop
            .ignored_ranges
            .lock()
            .unwrap()
            .entry(self.ctx.filename.to_string())
            .or_default()
            .push((block_start, block_end));
    }

    fn build_correction(
        &self,
        call: &ruby_prism::CallNode,
        block: &ruby_prism::BlockNode,
    ) -> Option<Correction> {
        let open_start = block.opening_loc().start_offset();
        let open_end = block.opening_loc().end_offset();
        let close_start = block.closing_loc().start_offset();
        let close_end = block.closing_loc().end_offset();
        let src = self.ctx.source.as_bytes();

        if self.is_braces(open_start) {
            // { ... } → do ... end
            Some(self.braces_to_do_end(
                call,
                block,
                open_start,
                open_end,
                close_start,
                close_end,
                src,
            ))
        } else {
            // do ... end → { ... }
            Some(self.do_end_to_braces(block, open_start, open_end, close_start, close_end, src))
        }
    }

    /// Replace `{` with `do`, `}` with `end`.
    /// Add space before `{` if missing, add space after `do` if body starts tight.
    /// Handle trailing comment on closing line by moving it before the block.
    fn braces_to_do_end(
        &self,
        call: &ruby_prism::CallNode,
        _block: &ruby_prism::BlockNode,
        open_start: usize,
        open_end: usize,
        close_start: usize,
        close_end: usize,
        src: &[u8],
    ) -> Correction {
        let mut edits: Vec<Edit> = Vec::new();

        // Check for trailing comment anywhere on closing line (after the `}`)
        let comment_on_close_line = self.find_comment_on_line_after(src, close_end);

        // --- Opening: replace `{` with `do` ---
        // Ensure space before `{` if none
        let need_space_before = open_start > 0 && !is_whitespace(src[open_start - 1]);
        let open_replacement = if need_space_before { " do" } else { "do" };

        // Check if we need space after `do` (if next char after `{` is not whitespace)
        let need_space_after_open = open_end < src.len() && !is_whitespace(src[open_end]);
        let open_full = if need_space_after_open {
            format!("{} ", open_replacement)
        } else {
            open_replacement.to_string()
        };

        edits.push(Edit {
            start_offset: open_start,
            end_offset: open_end,
            replacement: open_full,
        });

        // --- Closing: replace `}` with `end` ---
        if let Some((comment_text, comment_ws_start, comment_end)) = comment_on_close_line {
            // Move comment to line before outermost call start
            let call_start = self.outermost_call_start(call);
            edits.push(Edit {
                start_offset: call_start,
                end_offset: call_start,
                replacement: format!("{}\n", comment_text),
            });
            // Remove comment (and preceding whitespace) from close line.
            // If the comment removal would leave `}\n\n` (the close line has `}` + comment only),
            // also eat the `\n` after the comment to avoid leaving an extra blank line.
            let close_line_start = self.ctx.line_start(close_start);
            let content_between = &src[close_line_start..comment_ws_start];
            let only_brace_before_comment = content_between
                .iter()
                .all(|&b| b == b' ' || b == b'\t' || b == b'}');
            let removal_end = if only_brace_before_comment
                && comment_end < src.len()
                && src[comment_end] == b'\n'
            {
                comment_end + 1 // eat the `\n` too
            } else {
                comment_end
            };
            edits.push(Edit {
                start_offset: comment_ws_start,
                end_offset: removal_end,
                replacement: String::new(),
            });
            // Replace `}` with `end`
            let need_space_before_close = close_start > 0 && !is_whitespace(src[close_start - 1]);
            let close_replacement = if need_space_before_close {
                " end"
            } else {
                "end"
            };
            edits.push(Edit {
                start_offset: close_start,
                end_offset: close_end,
                replacement: close_replacement.to_string(),
            });
        } else {
            // Normal case: ensure space before `}` → `end`
            let need_space_before_close = close_start > 0 && !is_whitespace(src[close_start - 1]);
            let close_replacement = if need_space_before_close {
                " end"
            } else {
                "end"
            };
            edits.push(Edit {
                start_offset: close_start,
                end_offset: close_end,
                replacement: close_replacement.to_string(),
            });
        }

        Correction { edits }
    }

    /// Find a `# comment` on the same line as `after_offset`, scanning forward.
    /// Returns (comment_text, ws_before_comment_start, comment_end) if found.
    /// ws_before_comment_start = start of whitespace preceding `#`.
    /// comment_end = end of comment text (before `\n`), NOT including newline.
    fn find_comment_on_line_after(
        &self,
        src: &[u8],
        after_offset: usize,
    ) -> Option<(String, usize, usize)> {
        let mut i = after_offset;
        // Scan forward on same line looking for `#`
        while i < src.len() && src[i] != b'\n' {
            if src[i] == b'#' {
                // Found comment start. Walk back to find ws_start.
                let mut ws_start = i;
                while ws_start > after_offset && src[ws_start - 1] == b' ' {
                    ws_start -= 1;
                }
                // Find end of comment text (before `\n`)
                let mut text_end = i;
                while text_end < src.len() && src[text_end] != b'\n' {
                    text_end += 1;
                }
                let comment_text = String::from_utf8_lossy(&src[i..text_end]).to_string();
                return Some((comment_text, ws_start, text_end));
            }
            i += 1;
        }
        None
    }

    /// Replace `do` with `{`, `end` with `}`.
    /// Add space after `{` if body starts tight.
    /// If body has rescue/ensure: wrap body with `begin\n...\nend`.
    fn do_end_to_braces(
        &self,
        block: &ruby_prism::BlockNode,
        open_start: usize,
        open_end: usize,
        close_start: usize,
        close_end: usize,
        src: &[u8],
    ) -> Correction {
        let mut edits: Vec<Edit> = Vec::new();

        // Replace `do` with `{`
        edits.push(Edit {
            start_offset: open_start,
            end_offset: open_end,
            replacement: "{".to_string(),
        });

        // Ensure space after `{` — check char at open_end
        // (the char right after `do` in source, now after `{`)
        let need_space_after = open_end < src.len() && !is_whitespace(src[open_end]);
        if need_space_after {
            edits.push(Edit {
                start_offset: open_end,
                end_offset: open_end,
                replacement: " ".to_string(),
            });
        }

        // Handle begin_required: wrap body
        if self.block_needs_begin_wrap(block) {
            // Find body content start: skip past `do [params]\n` then skip leading whitespace
            // of first body line → insert `begin\n` there so indent stays on `begin`
            if let Some(content_start) = self.find_body_content_offset(src, open_end) {
                // Insert `begin\n` before content start (leading whitespace remains before `begin`)
                edits.push(Edit {
                    start_offset: content_start,
                    end_offset: content_start,
                    replacement: "begin\n".to_string(),
                });
            }
            // Replace `end` keyword with `end\n}` (wrap-close + delimiter)
            edits.push(Edit {
                start_offset: close_start,
                end_offset: close_end,
                replacement: "end\n}".to_string(),
            });
        } else {
            // Replace `end` with `}`
            edits.push(Edit {
                start_offset: close_start,
                end_offset: close_end,
                replacement: "}".to_string(),
            });
        }

        Correction { edits }
    }

    /// Check if block body needs `begin...end` wrapping (has rescue or ensure).
    fn block_needs_begin_wrap(&self, block: &ruby_prism::BlockNode) -> bool {
        if let Some(body) = block.body() {
            return self.node_has_rescue_or_ensure(&body);
        }
        false
    }

    fn node_has_rescue_or_ensure(&self, node: &Node) -> bool {
        match node {
            Node::BeginNode { .. } => {
                let begin = node.as_begin_node().unwrap();
                begin.rescue_clause().is_some() || begin.ensure_clause().is_some()
            }
            _ => false,
        }
    }

    /// Find offset of first body content (non-whitespace) after `do [params]\n`.
    /// Inserts `begin\n` here so the line's existing indent stays before `begin`.
    fn find_body_content_offset(&self, src: &[u8], after_open: usize) -> Option<usize> {
        // Skip past the rest of the `do` line (params + any trailing content) until `\n`
        let mut i = after_open;
        while i < src.len() && src[i] != b'\n' {
            i += 1;
        }
        if i < src.len() {
            i += 1; // skip `\n`
        }
        // i is now start of first body line; skip its leading whitespace
        while i < src.len() && (src[i] == b' ' || src[i] == b'\t') {
            i += 1;
        }
        if i < src.len() { Some(i) } else { None }
    }
}

impl Visit<'_> for BlockVisitor<'_> {
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode) {
        // Phase 1: Collect ignored blocks (arguments to unparenthesized calls)
        self.collect_ignored_from_call(node);

        // RuboCop's traversal dispatches the receiver's block before the
        // enclosing chained call. Prism's default visitor is parent-first, so
        // visit children before checking this call to preserve that ordering.
        if let Some(receiver) = node.receiver() {
            self.collect_receiver_block_in_chained_block_call(&receiver, node);
            self.visit(&receiver);
        }
        if let Some(arguments) = node.arguments() {
            ruby_prism::visit_arguments_node(self, &arguments);
        }

        // Phase 2: Check block attached to this call.
        if let Some(block_node) = node.block() {
            if let Some(block) = block_node.as_block_node() {
                self.check_block(node, &block);
            }
            self.visit(&block_node);
        }
    }
}

impl BlockVisitor<'_> {
    fn collect_receiver_block_in_chained_block_call(
        &mut self,
        receiver: &Node,
        call: &ruby_prism::CallNode,
    ) {
        if self.cop.enforced_style != EnforcedStyle::LineCountBased {
            return;
        }
        let Some(block_node) = call.block() else {
            return;
        };
        let Some(block) = block_node.as_block_node() else {
            return;
        };
        if self.proper_block_style(call, &block) {
            return;
        }
        if !self.is_multiline(
            block.opening_loc().start_offset(),
            block.closing_loc().end_offset(),
        ) {
            return;
        }
        self.collect_blocks_from_node(receiver);
    }
}

/// Check if trimmed text ends with a keyword (preceded by non-alphanumeric or start of string)
fn ends_with_keyword(text: &str, keyword: &str) -> bool {
    if !text.ends_with(keyword) {
        return false;
    }
    let prefix_len = text.len() - keyword.len();
    if prefix_len == 0 {
        return true;
    }
    let prev = text.as_bytes()[prefix_len - 1];
    !prev.is_ascii_alphanumeric() && prev != b'_'
}

fn is_whitespace(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

fn is_operator_method(name: &str) -> bool {
    matches!(
        name,
        "+" | "-"
            | "*"
            | "/"
            | "%"
            | "**"
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "<=>"
            | "<<"
            | ">>"
            | "&"
            | "|"
            | "^"
            | "~"
            | "!"
            | "[]"
            | "[]="
            | "+@"
            | "-@"
    )
}

impl Cop for BlockDelimiters {
    fn name(&self) -> &'static str {
        "Style/BlockDelimiters"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut visitor = BlockVisitor::new(self, ctx);
        visitor.visit_program_node(node);
        visitor.offenses
    }
}

crate::register_cop!("Style/BlockDelimiters", |cfg| {
    let cop_config = cfg.get_cop_config("Style/BlockDelimiters");
    let style = cop_config
        .and_then(|c| c.enforced_style.as_ref())
        .map(|s| match s.as_str() {
            "semantic" => EnforcedStyle::Semantic,
            "braces_for_chaining" => EnforcedStyle::BracesForChaining,
            "always_braces" => EnforcedStyle::AlwaysBraces,
            _ => EnforcedStyle::LineCountBased,
        })
        .unwrap_or(EnforcedStyle::LineCountBased);
    let allow_braces = cop_config
        .and_then(|c| c.raw.get("AllowBracesOnProceduralOneLiners"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let braces_required = cop_config
        .and_then(|c| c.raw.get("BracesRequiredMethods"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let functional = cop_config
        .and_then(|c| c.raw.get("FunctionalMethods"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let procedural = cop_config
        .and_then(|c| c.raw.get("ProceduralMethods"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let allowed_methods = cop_config
        .and_then(|c| c.raw.get("AllowedMethods"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| vec!["lambda".to_string(), "proc".to_string(), "it".to_string()]);
    let allowed_patterns = cop_config
        .and_then(|c| c.raw.get("AllowedPatterns"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Some(Box::new(BlockDelimiters::with_config(
        style,
        allow_braces,
        braces_required,
        functional,
        procedural,
        allowed_methods,
        allowed_patterns,
    )))
});
