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
use crate::helpers::parentheses::{self, Parenthesized};
use crate::offense::{Correction, Location, Offense, Severity};
use ruby_prism::Node;

#[derive(Default)]
pub struct RedundantParentheses {
    ternary_parentheses_required: bool,
    allow_in_multiline_conditions: bool,
    allow_nested_semantic_logical: bool,
    legacy_root_only_logical: bool,
}

impl RedundantParentheses {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(
        ternary_parentheses_required: bool,
        allow_in_multiline_conditions: bool,
        allow_nested_semantic_logical: bool,
        legacy_root_only_logical: bool,
    ) -> Self {
        Self {
            ternary_parentheses_required,
            allow_in_multiline_conditions,
            allow_nested_semantic_logical,
            legacy_root_only_logical,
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

        let parens_allowed_or_ignore = parentheses::with_inner(&body, |inner| {
            let current = Parenthesized::new(ctx.source, parens, &body, inner);
            self.parens_allowed(&current, &pctx)
        });
        if parens_allowed_or_ignore {
            return;
        }

        // RuboCop's `find_offense_message` cascade runs against the inner
        // node — Prism's StatementsNode child of Parens is transparent.
        parentheses::with_inner(&body, |inner| {
            let current = Parenthesized::new(ctx.source, parens, &body, inner);
            self.check(&current, &pctx, ctx, offenses);
        });
    }

    /// RuboCop: combined `parens_allowed?` + `ignore_syntax?`.
    fn parens_allowed(&self, current: &Parenthesized, path: &AstPath) -> bool {
        self.allowed_pin_operator(current, path)
            || self.multiline_control_flow_statement(current, path)
            || self.condition_no_space_before_paren(current, path)
            || current.touches_keyword()
            || path.is_range_operand()
            || self.range_outside_call_arg(current, path)
            || self.raised_to_power_negative_numeric(current, path)
            || self.like_method_argument_parentheses(current, path)
            || path.is_splat()
            || current.inner.basic_conditional()
            || self.shorthand_assignment_receiver(current, path)
            || current.inner.shorthand_assignment()
            || self.setter_rhs_parentheses(current, path)
            || self.infix_operator_assignment_rhs(current, path)
            || self.parenthesized_call_arg_skip(current, path)
            || self.unparenthesized_call_arg_skip(current, path)
            || self.assignment_in_condition(current, path)
            || self.assignment_call_receiver(current, path)
            || self.logical_in_ternary_condition(current, path)
            || self.comparison_in_ternary_condition(current, path)
            || current.inner.keyword_with_bare_args(current.source())
            || self.unary_op_in_call_receiver(current, path)
            || self.unary_in_chained_unary_minus(current, path)
            || self.binary_op_skip(current, path)
            || self.call_receiver_skip(current, path)
            || self.ternary_branch_with_required_parens(current, path)
            || self.hash_value_operator_call_with_args(current, path)
            || self.assignment_with_kw_or_compound(current, path)
            || self.do_end_chain_in_context(current, path)
            || current.inner.lambda_proc_do_end(current.source())
            || self.do_end_in_unparen_call(current, path)
            || self.rescue_modifier_in_disallowed_context(current, path)
            || self.pattern_match_in_disallowed_context(current, path)
            || self.ternary_parens_required_by_config(path)
            || self.multiline_logical_when_allowed(current, path)
    }

    /// RuboCop: `check(begin_node)` + `check_send` + `check_unary`, fused.
    /// `find_offense_message` always returns a message; only `check_send` /
    /// `check_unary`-specific gates skip emission.
    fn check(
        &self,
        current: &Parenthesized,
        path: &AstPath,
        ctx: &CheckContext,
        offenses: &mut Vec<Offense>,
    ) {
        // Nested `((x))` — outer covers it unless inner is a range (the outer
        // bail wouldn't reach a range otherwise).
        if let Node::ParenthesesNode { .. } = current.inner {
            let inner_body = match current.inner.as_parentheses_node().unwrap().body() {
                Some(b) => b,
                None => return,
            };
            if !parentheses::with_inner(&inner_body, |d| matches!(d, Node::RangeNode { .. })) {
                return;
            }
        }

        // Operator-method call (e.g. `(a==b)+c`) inside a binary slot — the
        // operator method call is the parent, not the parens' content.
        if let Node::CallNode { .. } = current.inner {
            let call = current.inner.as_call_node().unwrap();
            let m = node_name!(call);
            if pred::operator_method(&m)
                && !pred::unary_operation(&call)
                && call.call_operator_loc().is_none()
                && (path.is_binary_op() || path.is_exponent_base() || path.is_exponent_power())
            {
                return;
            }
        }

        let msg = match self.find_offense_message(current, path) {
            Some(message) => message,
            None if pred::compound_statements(current.body) => "a method call",
            None if current.inner.unary_operation() => {
                if !unary_with_redundant_parentheses(current.inner, path, current.source()) {
                    return;
                }
                "a unary operation"
            }
            None if method_call_with_redundant_parentheses(current.inner, path) => "a method call",
            None => return,
        };

        // `-(1.foo)` keeps parens — without them, `-1.foo` parses as `(-1).foo`.
        if matches!(msg, "a method call" | "a unary operation")
            && current.inner.call_chain_starts_with_int()
        {
            return;
        }

        let full = format!("Don't use parentheses around {}.", msg);
        offenses.push(
            Offense::new(
                RedundantParentheses::NAME,
                &full,
                Severity::Convention,
                current.offense_location(),
                ctx.filename,
            )
            .with_correction(current.remove_correction()),
        );
    }

    /// RuboCop: `find_offense_message(begin_node, node)`.
    fn find_offense_message(
        &self,
        current: &Parenthesized,
        path: &AstPath,
    ) -> Option<&'static str> {
        let kind = classify(current.inner);
        let single_range = matches!(current.inner, Node::RangeNode { .. })
            && !pred::compound_statements(current.body);
        match kind {
            "a keyword" | "a variable" | "a constant" => return Some(kind),
            "a literal" if !single_range => return Some(kind),
            _ => {}
        }
        if path.is_block_body() {
            return Some("block body");
        }
        if kind == "an assignment" && parser_parent_is_root_or_begin(path) {
            return Some(kind);
        }
        if matches!(kind, "an expression" | "a one-line pattern matching") {
            return Some(kind);
        }
        if path.is_interpolation() {
            return Some("an interpolated expression");
        }
        if path.is_call_arg() {
            return Some("a method argument");
        }
        if kind == "a one-line rescue" && path.is_rescue_modifier_restricted_context() {
            return None;
        }
        if kind == "a one-line rescue" {
            return Some(kind);
        }
        if path.is_call_receiver() {
            return None;
        }
        if matches!(current.inner, Node::AndNode { .. } | Node::OrNode { .. }) {
            if self.legacy_root_only_logical && parser_parent_exists(path) {
                return None;
            }
            if current.inner.keyword_logical(current.source()) && parser_parent_exists(path) {
                return None;
            }
            if current.multiline() && self.allow_in_multiline_conditions {
                return None;
            }
            if matches!(
                path.parent(),
                Some(
                    Node::OrNode { .. }
                        | Node::CallNode { .. }
                        | Node::SplatNode { .. }
                        | Node::AssocSplatNode { .. }
                )
            ) {
                return None;
            }
            if matches!(current.inner, Node::OrNode { .. })
                && matches!(path.parent(), Some(Node::AndNode { .. }))
            {
                return None;
            }
            if path.is_ternary_branch() || path.is_ternary_condition() {
                return None;
            }
            return Some("a logical expression");
        }
        if kind == "a comparison expression" {
            return parser_parent_is_absent(path).then_some(kind);
        }
        None
    }

    // ── parens_allowed? predicates (mirror RuboCop's named methods) ─────────

    fn allowed_pin_operator(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_pin_expression()
            && !matches!(
                current.inner,
                Node::LocalVariableReadNode { .. }
                    | Node::InstanceVariableReadNode { .. }
                    | Node::ClassVariableReadNode { .. }
                    | Node::GlobalVariableReadNode { .. }
            )
    }

    fn range_outside_call_arg(&self, current: &Parenthesized, path: &AstPath) -> bool {
        matches!(current.inner, Node::RangeNode { .. }) && !path.is_call_arg()
    }

    fn raised_to_power_negative_numeric(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_exponent_base() && current.inner.negative_numeric(current.source())
    }

    fn assignment_in_condition(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_condition() && current.inner.assignment()
    }

    fn shorthand_assignment_receiver(&self, current: &Parenthesized, path: &AstPath) -> bool {
        (path.is_call_receiver() || path.is_binary_op()) && current.inner.shorthand_assignment()
    }

    fn setter_rhs_parentheses(&self, current: &Parenthesized, path: &AstPath) -> bool {
        let Some(Node::CallNode { .. }) = path.parent() else {
            return false;
        };
        let parent = path.parent().unwrap().as_call_node().unwrap();
        let name = node_name!(parent);
        if !name.ends_with('=') || (name.as_ref() != "[]=" && pred::comparison_method(&name)) {
            return false;
        }
        if parent.receiver().map_or(false, |receiver| {
            let loc = receiver.location();
            loc.start_offset() == current.open && loc.end_offset() == current.close
        }) {
            return false;
        }
        if name.as_ref() == "[]=" {
            return current.inner.logical_operation()
                || current.inner.basic_conditional()
                || infix_operator_call_with_args(current.inner);
        }
        true
    }

    fn infix_operator_assignment_rhs(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_assignment() && infix_operator_call_with_args(current.inner)
    }

    fn logical_in_ternary_condition(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_ternary_condition() && current.inner.operator_keyword()
    }

    fn unary_op_in_call_receiver(&self, current: &Parenthesized, path: &AstPath) -> bool {
        current.inner.unary_operation() && path.is_call_receiver()
    }

    fn multiline_control_flow_statement(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_flow_control_or_keyword_call() && current.multiline()
    }

    fn condition_no_space_before_paren(&self, current: &Parenthesized, path: &AstPath) -> bool {
        if !path.is_condition() || current.open == 0 {
            return false;
        }
        let b = current.source().as_bytes()[current.open - 1];
        b != b' ' && b != b'\t' && b != b'\n'
    }

    fn like_method_argument_parentheses(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_method_call_unparen()
            && !path.call_has_parens()
            && ((path.is_first_arg() && current.inner.starts_with_hash()) || path.arg_count() == 1)
    }

    fn parenthesized_call_arg_skip(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_call_arg()
            && (current.inner.modifier_conditional(current.source())
                || current.inner.unparenthesized_call()
                || current.inner.rescue_modifier()
                || pred::compound_statements(current.body))
    }

    fn unparenthesized_call_arg_skip(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_method_call_unparen()
            && (current.inner.logical_operation()
                || current.inner.assignment()
                || current.inner.basic_conditional()
                || current.inner.modifier_conditional(current.source())
                || current.inner.rescue_modifier()
                || infix_operator_call_with_args(current.inner)
                || pred::compound_statements(current.body))
    }

    fn assignment_call_receiver(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_call_receiver() && current.inner.assignment()
    }

    fn comparison_in_ternary_condition(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_ternary_condition()
            && matches!(current.inner, Node::CallNode { .. })
            && pred::comparison_method(&node_name!(current.inner.as_call_node().unwrap()))
    }

    fn unary_in_chained_unary_minus(&self, current: &Parenthesized, path: &AstPath) -> bool {
        if !path.is_unary_op_operand() {
            return false;
        }
        let op = path.operator();
        if !matches!(op.as_deref(), Some("-@") | Some("+@")) {
            return false;
        }
        matches!(current.inner, Node::CallNode { .. })
            && current.inner.as_call_node().unwrap().receiver().is_some()
    }

    fn binary_op_skip(&self, current: &Parenthesized, path: &AstPath) -> bool {
        if !path.is_binary_op() {
            return false;
        }
        let op_owned = path.operator();
        let op = op_owned.as_deref().unwrap_or("");
        if pred::logical_parens_needed(current.source(), current.inner, op) {
            return true;
        }
        let inner_logical = current.inner.logical_operation();
        if self.allow_nested_semantic_logical
            && inner_logical
            && matches!(
                path.parent(),
                Some(Node::AndNode { .. } | Node::OrNode { .. })
            )
        {
            return true;
        }
        let inner_call_name = || node_name!(current.inner.as_call_node().unwrap());
        if pred::arith_op(op) && inner_logical {
            return true;
        }
        if pred::comparison_method(op) && inner_logical {
            return true;
        }
        if pred::logical_op(op)
            && matches!(current.inner, Node::CallNode { .. })
            && pred::comparison_method(&inner_call_name())
        {
            return true;
        }
        if op == "=~" && inner_logical {
            return true;
        }
        if current.inner.keyword_logical(current.source()) && pred::kw_logical_op(op) {
            return true;
        }
        if pred::comparison_method(op)
            && matches!(current.inner, Node::CallNode { .. })
            && pred::arith_op(&inner_call_name())
        {
            return true;
        }
        current.inner.unparenthesized_call()
            || current.inner.unary_with_unparenthesized_call()
            || current.inner.assignment()
            || pred::compound_statements(current.body)
    }

    fn call_receiver_skip(&self, current: &Parenthesized, path: &AstPath) -> bool {
        if !path.is_call_receiver() {
            return false;
        }
        match current.inner {
            Node::AndNode { .. } | Node::OrNode { .. } => return true,
            Node::CallNode { .. } => {
                let m = node_name!(current.inner.as_call_node().unwrap());
                if pred::comparison_method(&m) || m == "&" {
                    return true;
                }
                if current.inner.operator_call_with_args() {
                    return true;
                }
                if current.inner.has_do_end(current.source()) {
                    return true;
                }
            }
            _ => {}
        }
        current.inner.starts_with_hash() && path.has_unparen_call_ancestor
    }

    fn ternary_branch_with_required_parens(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_ternary_branch()
            && (current.inner.operator_keyword()
                || current.inner.rescue_modifier()
                || infix_operator_call_with_args(current.inner)
                || matches!(current.inner, Node::CaseNode { .. } | Node::IfNode { .. }))
    }

    fn hash_value_operator_call_with_args(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_hash() && current.inner.operator_call_with_args()
    }

    fn assignment_with_kw_or_compound(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_assignment()
            && (current.inner.keyword_logical(current.source())
                || pred::compound_statements(current.body))
    }

    fn do_end_chain_in_context(&self, current: &Parenthesized, path: &AstPath) -> bool {
        current.inner.has_do_end_chain(current.source()) && path.is_do_end_chain_context()
    }

    fn do_end_in_unparen_call(&self, current: &Parenthesized, path: &AstPath) -> bool {
        path.is_method_call_unparen() && current.inner.has_do_end(current.source())
    }

    fn rescue_modifier_in_disallowed_context(
        &self,
        current: &Parenthesized,
        path: &AstPath,
    ) -> bool {
        current.inner.rescue_modifier() && path.is_rescue_modifier_restricted_context()
    }

    fn pattern_match_in_disallowed_context(&self, current: &Parenthesized, path: &AstPath) -> bool {
        current.inner.pattern_match() && path.is_pattern_match_restricted_context()
    }

    fn ternary_parens_required_by_config(&self, path: &AstPath) -> bool {
        self.ternary_parentheses_required && path.is_ternary_condition()
    }

    fn multiline_logical_when_allowed(&self, current: &Parenthesized, _path: &AstPath) -> bool {
        self.allow_in_multiline_conditions
            && current.inner.logical_operation()
            && current.multiline()
    }
}

fn infix_operator_call_with_args(node: &Node) -> bool {
    let Node::CallNode { .. } = node else {
        return false;
    };
    let call = node.as_call_node().unwrap();
    let name = node_name!(call);
    pred::operator_method(&name)
        && call
            .arguments()
            .map_or(false, |args| args.arguments().iter().count() > 0)
}

fn parser_parent_is_absent(path: &AstPath) -> bool {
    match path.parent() {
        None => true,
        Some(Node::ProgramNode { .. }) => {
            path.parent()
                .unwrap()
                .as_program_node()
                .unwrap()
                .statements()
                .body()
                .iter()
                .count()
                == 1
        }
        _ => false,
    }
}

fn parser_parent_exists(path: &AstPath) -> bool {
    !parser_parent_is_absent(path)
}

fn parser_parent_is_root_or_begin(path: &AstPath) -> bool {
    matches!(
        path.parent(),
        None | Some(Node::ProgramNode { .. } | Node::ParenthesesNode { .. })
    )
}

fn unary_with_redundant_parentheses(node: &Node, path: &AstPath, source: &str) -> bool {
    let Node::CallNode { .. } = node else {
        return method_call_with_redundant_parentheses(node, path);
    };
    let call = node.as_call_node().unwrap();
    if !pred::unary_operation(&call) {
        return method_call_with_redundant_parentheses(node, path);
    }
    let start = call.location().start_offset();
    if node_name!(call).as_ref() == "!"
        && source[start..].starts_with("not")
        && source
            .as_bytes()
            .get(start + 3)
            .is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
    {
        return false;
    }
    call.receiver()
        .is_some_and(|receiver| unary_with_redundant_parentheses(&receiver, path, source))
}

fn method_call_with_redundant_parentheses(node: &Node, path: &AstPath) -> bool {
    match node {
        Node::CallNode { .. } => {
            let call = node.as_call_node().unwrap();
            if node.unary_operation() {
                return false;
            }
            if square_brackets_call(node) {
                return true;
            }
            if infix_operator_call_with_args(node) {
                return singular_parenthesized_parent(path)
                    && !nontrivial_operator_call_operand(&call);
            }
            if singular_parenthesized_parent(path) {
                return true;
            }
            let has_args = call
                .arguments()
                .map_or(false, |args| args.arguments().iter().count() > 0);
            !has_args
                || call.opening_loc().is_some_and(|loc| loc.as_slice() == b"(")
                || square_brackets_call(node)
        }
        Node::SuperNode { .. } | Node::YieldNode { .. } | Node::DefinedNode { .. } => true,
        _ => false,
    }
}

fn singular_parenthesized_parent(path: &AstPath) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    if path.is_array() {
        let array = parent.as_array_node().unwrap();
        return array.elements().iter().count() == 1;
    }
    matches!(
        parent,
        Node::ProgramNode { .. }
            | Node::StatementsNode { .. }
            | Node::ReturnNode { .. }
            | Node::NextNode { .. }
            | Node::BreakNode { .. }
    )
}

fn square_brackets_call(node: &Node) -> bool {
    let Node::CallNode { .. } = node else {
        return false;
    };
    let call = node.as_call_node().unwrap();
    node_name!(call).as_ref() == "[]" && call.opening_loc().is_some()
}

fn nontrivial_operator_call_operand(call: &ruby_prism::CallNode) -> bool {
    call.receiver()
        .is_some_and(|receiver| nontrivial_call_operand(&receiver))
        || call.arguments().is_some_and(|args| {
            args.arguments()
                .iter()
                .any(|arg| nontrivial_call_operand(&arg))
        })
}

fn nontrivial_call_operand(node: &Node) -> bool {
    let Node::CallNode { .. } = node else {
        return false;
    };
    let call = node.as_call_node().unwrap();
    call.receiver().is_some()
        || call.opening_loc().is_some()
        || call
            .arguments()
            .is_some_and(|args| args.arguments().iter().count() > 0)
}

/// RuboCop: a fold of `node.literal? / variable? / constant? / assignment? /
/// expression? / one-line-pattern-matching? / comparison_method? / unary_op?`.
fn classify(node: &Node) -> &'static str {
    if node.literal() {
        return "a literal";
    }
    if node.keyword() {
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
        _ if node.pattern_match() => "a one-line pattern matching",
        _ if node.rescue_modifier() => "a one-line rescue",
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
        cfg.rubocop_version_at_most(1, 81),
        cfg.rubocop_version_before(1, 58, 0),
    )))
});
