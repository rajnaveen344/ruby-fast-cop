//! Style/RedundantParentheses — Rust port of
//! `lib/rubocop/cop/style/redundant_parentheses.rb`.
//!
//! Layout mirrors RuboCop's predicate cascade:
//!
//!   on_begin
//!     -> parens_allowed? || ignore_syntax?  (early bail, no offense)
//!     -> check
//!          -> find_offense_message  (the message-returning ladder)
//!          -> check_send / check_unary  (call-shape special cases)
//!
//! Traversal goes through `crate::ast::walk`, so `ancestors` gives us
//! `node.parent` / `each_ancestor` for free — no manual stack like the
//! pre-wrapper version (~350 LOC of plumbing gone).
//!
//! `AstPath` holds the parens node, its effective parent (skipping transparent
//! wrappers like StatementsNode/ArgumentsNode/ElseNode), and the
//! has-unparen-call-ancestor flag. Each "slot" question (`is_call_receiver`,
//! `is_condition`, etc.) inspects the parent shape directly — same style as
//! RuboCop's `parent.if_type? && parent.condition == node`.

use crate::ast;
use crate::ast::predicates as pred;
use crate::ast::{AstPath, NodeExt};
use crate::cops::{CheckContext, Cop};
use crate::corrector::parentheses as parentheses_corrector;
use crate::helpers::parentheses;
use crate::offense::{Correction, Location, Offense, Severity};
use ruby_prism::Node;

#[derive(Default)]
pub struct RedundantParentheses {
    ternary_parentheses_required: bool,
    allow_in_multiline_conditions: bool,
}

impl RedundantParentheses {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(
        ternary_parentheses_required: bool,
        allow_in_multiline_conditions: bool,
    ) -> Self {
        Self {
            ternary_parentheses_required,
            allow_in_multiline_conditions,
        }
    }
}

impl Cop for RedundantParentheses {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let root = node.as_node();
        let mut offenses = Vec::new();
        ast::walk(&root, |n, ancestors| match n {
            Node::PinnedExpressionNode { .. } => {
                check_pinned(n, ctx, &mut offenses);
            }
            Node::ParenthesesNode { .. } => {
                self.on_begin(n, ancestors, ctx, &mut offenses);
            }
            _ => {}
        });
        offenses
    }
}

impl RedundantParentheses {
    /// RuboCop: `on_begin(node)`.
    fn on_begin(
        &self,
        parens: &Node,
        ancestors: &[Node],
        ctx: &CheckContext,
        offenses: &mut Vec<Offense>,
    ) {
        let pn = parens.as_parentheses_node().unwrap();
        let body = match pn.body() {
            Some(b) => b,
            None => return, // empty_parentheses?
        };

        let pctx = AstPath::new(ctx.source, parens, ancestors);
        let open = parens.location().start_offset();
        let close = parens.location().end_offset();

        let parens_allowed_or_ignore = parentheses::with_inner(&body, |inner| {
            self.parens_allowed(inner, &body, &pctx, ctx, open, close)
        });
        if parens_allowed_or_ignore {
            return;
        }

        // RuboCop's `find_offense_message` cascade runs against the inner
        // node — Prism's StatementsNode child of Parens is transparent.
        parentheses::with_inner(&body, |inner| {
            self.check(&body, inner, &pctx, ctx, open, close, offenses);
        });
    }

    /// RuboCop: combined `parens_allowed?` + `ignore_syntax?`.
    fn parens_allowed(
        &self,
        inner: &Node,
        body: &Node,
        p: &AstPath,
        ctx: &CheckContext,
        open: usize,
        close: usize,
    ) -> bool {
        self.allowed_pin_operator(inner, p)
            || self.multiline_control_flow_statements(p, ctx, open, close)
            || self.condition_no_space_before_paren(p, ctx, open)
            || self.touches_keyword(ctx, open, close)
            || p.is_range_operand()
            || self.range_outside_call_arg(inner, p)
            || self.raised_to_power_negative_numeric(inner, p, ctx)
            || self.like_method_argument_parentheses(inner, p)
            || p.is_splat()
            || self.parenthesized_call_arg_skip(inner, body, p, ctx)
            || self.assignment_in_condition(inner, p)
            || self.logical_in_ternary_condition(inner, p)
            || self.comparison_in_ternary_condition(inner, p)
            || inner.keyword_with_bare_args(ctx.source)
            || self.unary_op_in_call_receiver(inner, p)
            || self.unary_in_chained_unary_minus(inner, p)
            || self.binary_op_skip(inner, body, p, ctx)
            || self.call_receiver_skip(inner, p, ctx)
            || self.ternary_branch_with_required_parens(inner, p)
            || self.hash_value_operator_call_with_args(inner, p)
            || self.assignment_with_kw_or_compound(inner, body, p, ctx)
            || self.do_end_chain_in_context(inner, p, ctx)
            || inner.lambda_proc_do_end(ctx.source)
            || self.do_end_in_unparen_call(inner, p, ctx)
            || self.rescue_modifier_in_disallowed_context(inner, p)
            || self.pattern_match_in_disallowed_context(inner, p)
            || self.ternary_parens_required_by_config(p)
            || self.multiline_logical_when_allowed(inner, ctx, open, close)
    }

    /// RuboCop: `check(begin_node)` + `check_send` + `check_unary`, fused.
    /// `find_offense_message` always returns a message; only `check_send` /
    /// `check_unary`-specific gates skip emission.
    fn check(
        &self,
        body: &Node,
        inner: &Node,
        p: &AstPath,
        ctx: &CheckContext,
        open: usize,
        close: usize,
        offenses: &mut Vec<Offense>,
    ) {
        // Nested `((x))` — outer covers it unless inner is a range (the outer
        // bail wouldn't reach a range otherwise).
        if let Node::ParenthesesNode { .. } = inner {
            let inner_body = match inner.as_parentheses_node().unwrap().body() {
                Some(b) => b,
                None => return,
            };
            if !parentheses::with_inner(&inner_body, |d| matches!(d, Node::RangeNode { .. })) {
                return;
            }
        }

        // Operator-method call (e.g. `(a==b)+c`) inside a binary slot — the
        // operator method call is the parent, not the parens' content.
        if let Node::CallNode { .. } = inner {
            let call = inner.as_call_node().unwrap();
            let m = node_name!(call);
            if pred::operator_method(&m)
                && !pred::unary_operation(&call)
                && call.call_operator_loc().is_none()
                && (p.is_binary_op() || p.is_exponent_base() || p.is_exponent_power())
            {
                return;
            }
        }

        let msg = self.find_offense_message(body, inner, p);

        // `-(1.foo)` keeps parens — without them, `-1.foo` parses as `(-1).foo`.
        if (msg == "a method call" || msg == "a unary operation")
            && inner.call_chain_starts_with_int()
        {
            return;
        }

        emit(ctx, body, msg, open, close, offenses);
    }

    /// RuboCop: `find_offense_message(begin_node, node)`. Never returns
    /// `None`; AstPath slot-checks stand in for `node.parent`.
    fn find_offense_message(&self, body: &Node, inner: &Node, p: &AstPath) -> &'static str {
        let kind = classify(inner);
        let single_range =
            matches!(inner, Node::RangeNode { .. }) && !pred::compound_statements(body);
        match kind {
            "a keyword" | "a variable" | "a constant" => return kind,
            "a literal" if !single_range => return kind,
            _ => {}
        }
        if p.is_block_body() {
            return "block body";
        }
        if p.is_def_body() {
            return kind;
        }
        match kind {
            "an assignment" | "an expression" | "a one-line pattern matching" => return kind,
            _ => {}
        }
        if p.is_interpolation() {
            return "an interpolated expression";
        }
        if p.is_call_arg() {
            return "a method argument";
        }
        kind
    }

    // ── parens_allowed? predicates (mirror RuboCop's named methods) ─────────

    fn allowed_pin_operator(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_pin_expression()
            && !matches!(
                inner,
                Node::LocalVariableReadNode { .. }
                    | Node::InstanceVariableReadNode { .. }
                    | Node::ClassVariableReadNode { .. }
                    | Node::GlobalVariableReadNode { .. }
            )
    }

    fn range_outside_call_arg(&self, inner: &Node, p: &AstPath) -> bool {
        matches!(inner, Node::RangeNode { .. }) && !p.is_call_arg()
    }

    fn raised_to_power_negative_numeric(
        &self,
        inner: &Node,
        p: &AstPath,
        ctx: &CheckContext,
    ) -> bool {
        p.is_exponent_base() && inner.negative_numeric(ctx.source)
    }

    fn assignment_in_condition(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_condition() && inner.assignment()
    }

    fn logical_in_ternary_condition(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_ternary_condition() && inner.operator_keyword()
    }

    fn unary_op_in_call_receiver(&self, inner: &Node, p: &AstPath) -> bool {
        inner.unary_operation() && p.is_call_receiver()
    }

    fn multiline_control_flow_statements(
        &self,
        p: &AstPath,
        ctx: &CheckContext,
        open: usize,
        close: usize,
    ) -> bool {
        (p.is_flow_control() || p.is_keyword_call())
            && ctx.line_of(open) != ctx.line_of(close - 1)
    }

    fn condition_no_space_before_paren(
        &self,
        p: &AstPath,
        ctx: &CheckContext,
        open: usize,
    ) -> bool {
        if !p.is_condition() || open == 0 {
            return false;
        }
        let b = ctx.source.as_bytes()[open - 1];
        b != b' ' && b != b'\t' && b != b'\n'
    }

    fn like_method_argument_parentheses(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_method_call_unparen()
            && !p.call_has_parens()
            && ((p.is_first_arg() && inner.starts_with_hash()) || p.arg_count() == 1)
    }

    fn parenthesized_call_arg_skip(
        &self,
        inner: &Node,
        body: &Node,
        p: &AstPath,
        ctx: &CheckContext,
    ) -> bool {
        p.is_call_arg()
            && (inner.modifier_conditional(ctx.source)
                || inner.unparenthesized_call()
                || matches!(inner, Node::RescueModifierNode { .. })
                || pred::compound_statements(body))
    }

    fn comparison_in_ternary_condition(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_ternary_condition()
            && matches!(inner, Node::CallNode { .. })
            && pred::comparison_method(&node_name!(inner.as_call_node().unwrap()))
    }

    fn unary_in_chained_unary_minus(&self, inner: &Node, p: &AstPath) -> bool {
        if !p.is_unary_op_operand() {
            return false;
        }
        let op = p.operator();
        if !matches!(op.as_deref(), Some("-@") | Some("+@")) {
            return false;
        }
        matches!(inner, Node::CallNode { .. }) && inner.as_call_node().unwrap().receiver().is_some()
    }

    fn binary_op_skip(
        &self,
        inner: &Node,
        body: &Node,
        p: &AstPath,
        ctx: &CheckContext,
    ) -> bool {
        if !p.is_binary_op() {
            return false;
        }
        let op_owned = p.operator();
        let op = op_owned.as_deref().unwrap_or("");
        if pred::logical_parens_needed(ctx.source, inner, op) {
            return true;
        }
        let inner_logical = matches!(inner, Node::AndNode { .. } | Node::OrNode { .. });
        let inner_call_name = || node_name!(inner.as_call_node().unwrap());
        if pred::arith_op(op) && inner_logical {
            return true;
        }
        if pred::comparison_method(op) && inner_logical {
            return true;
        }
        if pred::logical_op(op)
            && matches!(inner, Node::CallNode { .. })
            && pred::comparison_method(&inner_call_name())
        {
            return true;
        }
        if op == "=~" && inner_logical {
            return true;
        }
        if inner.keyword_logical(ctx.source) && pred::kw_logical_op(op) {
            return true;
        }
        if pred::comparison_method(op)
            && matches!(inner, Node::CallNode { .. })
            && pred::arith_op(&inner_call_name())
        {
            return true;
        }
        inner.unparenthesized_call()
            || inner.unary_with_unparenthesized_call()
            || inner.assignment()
            || pred::compound_statements(body)
    }

    fn operator_call_with_args(&self, inner: &Node) -> bool {
        let Node::CallNode { .. } = inner else {
            return false;
        };
        let call = inner.as_call_node().unwrap();
        let m = node_name!(call);
        pred::operator_method(&m)
            && call.call_operator_loc().is_none()
            && call
                .arguments()
                .map_or(false, |a| a.arguments().iter().count() > 0)
            && call.opening_loc().is_none()
    }

    fn call_receiver_skip(&self, inner: &Node, p: &AstPath, ctx: &CheckContext) -> bool {
        if !p.is_call_receiver() {
            return false;
        }
        match inner {
            Node::AndNode { .. } | Node::OrNode { .. } => return true,
            Node::CallNode { .. } => {
                let m = node_name!(inner.as_call_node().unwrap());
                if pred::comparison_method(&m) || m == "&" {
                    return true;
                }
                if self.operator_call_with_args(inner) {
                    return true;
                }
                if inner.has_do_end(ctx.source) {
                    return true;
                }
            }
            _ => {}
        }
        // `x ({h}).merge(...)` — without parens `{h}` parses as a block.
        inner.starts_with_hash() && p.has_unparen_call_ancestor
    }

    fn ternary_branch_with_required_parens(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_ternary_branch()
            && (inner.operator_keyword()
                || matches!(
                    inner,
                    Node::RescueModifierNode { .. } | Node::CaseNode { .. } | Node::IfNode { .. }
                ))
    }

    fn hash_value_operator_call_with_args(&self, inner: &Node, p: &AstPath) -> bool {
        p.is_hash() && self.operator_call_with_args(inner)
    }

    fn assignment_with_kw_or_compound(
        &self,
        inner: &Node,
        body: &Node,
        p: &AstPath,
        ctx: &CheckContext,
    ) -> bool {
        (p.is_plain_assignment() || p.is_op_assignment())
            && (inner.keyword_logical(ctx.source) || pred::compound_statements(body))
    }

    fn do_end_chain_in_context(&self, inner: &Node, p: &AstPath, ctx: &CheckContext) -> bool {
        inner.has_do_end_chain(ctx.source)
            && (p.is_method_call_unparen()
                || p.is_hash()
                || p.is_plain_assignment()
                || p.is_other())
    }

    fn do_end_in_unparen_call(&self, inner: &Node, p: &AstPath, ctx: &CheckContext) -> bool {
        p.is_method_call_unparen() && inner.has_do_end(ctx.source)
    }

    fn ternary_parens_required_by_config(&self, p: &AstPath) -> bool {
        self.ternary_parentheses_required && p.is_ternary_condition()
    }

    fn rescue_modifier_in_disallowed_context(&self, inner: &Node, p: &AstPath) -> bool {
        matches!(inner, Node::RescueModifierNode { .. })
            && (p.is_condition()
                || p.is_array()
                || p.is_hash()
                || p.is_ternary_condition()
                || p.is_ternary_branch()
                || p.is_case_condition())
    }

    fn pattern_match_in_disallowed_context(&self, inner: &Node, p: &AstPath) -> bool {
        matches!(
            inner,
            Node::MatchPredicateNode { .. } | Node::MatchRequiredNode { .. }
        ) && (p.is_call_arg()
            || p.is_binary_op()
            || p.is_plain_assignment()
            || p.is_op_assignment()
            || p.is_endless_method_body())
    }

    fn multiline_logical_when_allowed(
        &self,
        inner: &Node,
        ctx: &CheckContext,
        open: usize,
        close: usize,
    ) -> bool {
        self.allow_in_multiline_conditions
            && matches!(inner, Node::AndNode { .. } | Node::OrNode { .. })
            && ctx.line_of(open) != ctx.line_of(close - 1)
    }

    fn touches_keyword(&self, ctx: &CheckContext, open: usize, close: usize) -> bool {
        let bytes = ctx.source.as_bytes();
        let touches =
            |b: u8, with_q: bool| b.is_ascii_alphanumeric() || b == b'_' || (with_q && b == b'?');
        (open > 0 && touches(bytes[open - 1], true))
            || (close < bytes.len() && touches(bytes[close], false))
    }
}

/// RuboCop: a fold of `node.literal? / variable? / constant? / assignment? /
/// expression? / one-line-pattern-matching? / comparison_method? / unary_op?`.
fn classify(node: &Node) -> &'static str {
    if node.literal() {
        return "a literal";
    }
    if is_keyword(node) {
        return "a keyword";
    }
    if node.variable() {
        return "a variable";
    }
    if node.constant() {
        return "a constant";
    }
    if node.assignment() {
        return "an assignment";
    }

    match node {
        Node::AndNode { .. } | Node::OrNode { .. } => "a logical expression",
        Node::MatchPredicateNode { .. } | Node::MatchRequiredNode { .. } => {
            "a one-line pattern matching"
        }
        Node::RescueModifierNode { .. } => "a one-line rescue",
        Node::LambdaNode { .. } => "an expression",

        Node::CallNode { .. } => {
            let call = node.as_call_node().unwrap();
            let m = node_name!(call);
            if node.comparison_call() {
                return "a comparison expression";
            }
            if node.unary_operation() {
                return "a unary operation";
            }
            if call.receiver().is_none() && (m == "lambda" || m == "proc") && call.block().is_some()
            {
                return "an expression";
            }
            "a method call"
        }

        Node::ParenthesesNode { .. } => {
            let pn = node.as_parentheses_node().unwrap();
            if let Some(b) = pn.body() {
                parentheses::with_inner(&b, classify)
            } else {
                "a method call"
            }
        }

        Node::StatementsNode { .. } => {
            let stmts = node.as_statements_node().unwrap();
            stmts
                .body()
                .iter()
                .next()
                .map(|n| classify(&n))
                .unwrap_or("a method call")
        }

        _ => "a method call",
    }
}

fn is_keyword(node: &Node) -> bool {
    matches!(
        node,
        Node::SourceFileNode { .. }
            | Node::SourceLineNode { .. }
            | Node::SourceEncodingNode { .. }
            | Node::SelfNode { .. }
            | Node::RedoNode { .. }
            | Node::RetryNode { .. }
            | Node::ReturnNode { .. }
            | Node::BreakNode { .. }
            | Node::NextNode { .. }
            | Node::YieldNode { .. }
            | Node::SuperNode { .. }
            | Node::ForwardingSuperNode { .. }
            | Node::DefinedNode { .. }
    )
}

fn emit(
    ctx: &CheckContext,
    body: &Node,
    msg: &str,
    open: usize,
    close: usize,
    offenses: &mut Vec<Offense>,
) {
    let full = format!("Don't use parentheses around {}.", msg);
    let loc = parentheses::offense_location(ctx.source, open, close);
    let offense = Offense::new(
        RedundantParentheses::NAME,
        &full,
        Severity::Convention,
        loc,
        ctx.filename,
    )
    .with_correction(parentheses_corrector::remove_surrounding_parens(
        ctx.source, body, open, close,
    ));

    offenses.push(offense);
}

/// RuboCop's separate pin path: `^(x)` is redundant for plain variables.
fn check_pinned(node: &Node, ctx: &CheckContext, offenses: &mut Vec<Offense>) {
    let pinned = node.as_pinned_expression_node().unwrap();
    let expr = pinned.expression();
    if !matches!(
        expr,
        Node::LocalVariableReadNode { .. }
            | Node::InstanceVariableReadNode { .. }
            | Node::ClassVariableReadNode { .. }
            | Node::GlobalVariableReadNode { .. }
    ) {
        return;
    }
    let lp = pinned.lparen_loc();
    let rp = pinned.rparen_loc();
    let (ps, pe) = (lp.start_offset(), rp.end_offset());
    let inner_src = ctx.src(lp.end_offset(), rp.start_offset());
    let offense = Offense::new(
        RedundantParentheses::NAME,
        "Don't use parentheses around a variable.",
        Severity::Convention,
        Location::from_offsets(ctx.source, ps, pe),
        ctx.filename,
    )
    .with_correction(Correction::replace(ps, pe, inner_src));
    offenses.push(offense);
}

fn read_redundant_parens_cross_cop_config(cfg: &crate::config::Config) -> (bool, bool) {
    let ternary_req = cfg
        .get_cop_config("Style/TernaryParentheses")
        .map(|c| {
            let enabled = c.enabled.unwrap_or(true);
            let style = c.enforced_style.as_deref().unwrap_or("");
            enabled
                && (style == "require_parentheses" || style == "require_parentheses_when_complex")
        })
        .unwrap_or(false);
    let allow_multiline = cfg
        .get_cop_config("Style/ParenthesesAroundCondition")
        .map(|c| {
            let enabled = c.enabled.unwrap_or(true);
            let allow = c
                .raw
                .get("AllowInMultilineConditions")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            enabled && allow
        })
        .unwrap_or(false);
    (ternary_req, allow_multiline)
}

crate::cop_meta!(RedundantParentheses, "Style/RedundantParentheses", |cfg| {
    let (ternary_req, allow_multiline) = read_redundant_parens_cross_cop_config(cfg);
    Some(Box::new(RedundantParentheses::with_config(
        ternary_req,
        allow_multiline,
    )))
});
