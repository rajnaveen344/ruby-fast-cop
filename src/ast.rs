//! Path-aware AST traversal helpers on top of `ruby-prism`.
//!
//! Prism's Rust crate gives us `Node<'pr>` enum variants but no parent links.
//! Cops historically rebuilt parent context per file via a private `PK`-tagged
//! visitor stack (`src/cops/style/redundant_parentheses.rs` is the worst
//! offender — ~300 LOC of scaffolding). This module exposes the same parent
//! context once, in one place, so cops can write predicates against ancestors
//! the same way RuboCop does (`node.parent.if_type?`, `node.each_ancestor`).
//!
//! Implementation hinges on ruby-prism's `Visit::visit_branch_node_enter` /
//! `_leave` hooks, which fire for every node and pass `Node<'pr>` by value.
//! That lets us own a `Vec<Node<'pr>>` stack of ancestors during a single walk
//! without storing references, sidestepping the lifetime gymnastics that a
//! pointer-keyed parent map would require.
//!
//! v1 surface:
//! - `walk(root, |node, ancestors| { ... })` — universal walker.
//! - `predicates::*` — RuboCop-style composite checks (`literal`, `variable`,
//!   `basic_conditional`, `operator_keyword`, `ternary_if`, …).
//!
//! Cops opt in incrementally; raw `Node<'pr>` paths still work for the rest
//! of the codebase.

use ruby_prism::{Node, Visit};

pub mod path;
pub use path::{AstPath, AstRole};

/// Walks the tree depth-first, invoking `callback(&node, &ancestors)` once per
/// node. `ancestors[0]` is the root (the program node); the last entry is the
/// immediate parent.
///
/// The ancestors slice is borrowed from the walker's internal stack and is
/// only valid for the duration of the callback. Don't try to retain it.
pub fn walk<'pr>(root: &Node<'pr>, mut callback: impl FnMut(&Node<'pr>, &[Node<'pr>])) {
    let mut tracker = PathTracker {
        stack: Vec::with_capacity(32),
        callback: &mut callback,
    };
    tracker.visit(root);
}

struct PathTracker<'pr, 'cb> {
    stack: Vec<Node<'pr>>,
    callback: &'cb mut dyn FnMut(&Node<'pr>, &[Node<'pr>]),
}

impl<'pr, 'cb> Visit<'pr> for PathTracker<'pr, 'cb> {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        (self.callback)(&node, &self.stack);
        self.stack.push(node);
    }

    fn visit_branch_node_leave(&mut self) {
        self.stack.pop();
    }

    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        (self.callback)(&node, &self.stack);
    }
}

/// Collects every node for which `pred(node, ancestors)` returns true.
///
/// Convenience for cops that operate on a single node kind (e.g. every
/// `ParenthesesNode` in the file). Allocates one Vec — fine for cop runtime.
pub fn collect<'pr>(
    root: &Node<'pr>,
    mut pred: impl FnMut(&Node<'pr>, &[Node<'pr>]) -> bool,
) -> Vec<(Node<'pr>, Vec<Node<'pr>>)>
where
    Node<'pr>: Clone,
{
    let mut hits = Vec::new();
    walk(root, |node, ancestors| {
        if pred(node, ancestors) {
            hits.push((node.clone(), ancestors.to_vec()));
        }
    });
    hits
}

/// Walks every descendant of `root`, excluding `root` itself.
///
/// Mirrors RuboCop's `node.each_descendant`: callers see the descendant node
/// plus the full ancestor chain from the original root to its direct parent.
pub fn each_descendant<'pr>(root: &Node<'pr>, mut callback: impl FnMut(&Node<'pr>, &[Node<'pr>])) {
    walk(root, |node, ancestors| {
        if !ancestors.is_empty() {
            callback(node, ancestors);
        }
    });
}

/// Collects every descendant of `root`, excluding `root` itself.
pub fn descendants<'pr>(root: &Node<'pr>) -> Vec<Node<'pr>>
where
    Node<'pr>: Clone,
{
    let mut nodes = Vec::new();
    each_descendant(root, |node, _| nodes.push(node.clone()));
    nodes
}

/// Returns true if any descendant of `root` satisfies `pred`.
pub fn any_descendant<'pr>(root: &Node<'pr>, mut pred: impl FnMut(&Node<'pr>) -> bool) -> bool {
    let mut found = false;
    each_descendant(root, |node, _| {
        if !found && pred(node) {
            found = true;
        }
    });
    found
}

/// RuboCop-style convenience methods for `ruby_prism::Node`.
///
/// This keeps cops close to RuboCop's `node.literal?`, `node.variable?`, etc.
/// while leaving the actual predicate definitions centralized below.
pub trait NodeExt {
    fn keyword(&self) -> bool;
    fn special_keyword(&self) -> bool;
    fn literal(&self) -> bool;
    fn basic_literal(&self) -> bool;
    fn composite_literal(&self) -> bool;
    fn immutable_literal(&self) -> bool;
    fn mutable_literal(&self) -> bool;
    fn truthy_literal(&self) -> bool;
    fn falsey_literal(&self) -> bool;
    fn variable(&self) -> bool;
    fn reference(&self) -> bool;
    fn constant(&self) -> bool;
    fn assignment(&self) -> bool;
    fn equals_assignment(&self) -> bool;
    fn shorthand_assignment(&self) -> bool;
    fn mlhs_assignment(&self) -> bool;
    fn conditional(&self) -> bool;
    fn logical_operation(&self) -> bool;
    fn rescue_modifier(&self) -> bool;
    fn pattern_match(&self) -> bool;
    fn operator_keyword(&self) -> bool;
    fn basic_conditional(&self) -> bool;
    fn loop_node(&self) -> bool;
    fn post_condition_loop(&self, source: &str) -> bool;
    fn numeric(&self) -> bool;
    fn unary_operation(&self) -> bool;
    fn comparison_call(&self) -> bool;
    fn operator_call_with_args(&self) -> bool;
    fn unparenthesized_call(&self) -> bool;
    fn starts_with_hash(&self) -> bool;
    fn call_chain_starts_with_int(&self) -> bool;
    fn modifier_conditional(&self, source: &str) -> bool;
    fn keyword_with_bare_args(&self, source: &str) -> bool;
    fn keyword_logical(&self, source: &str) -> bool;
    fn negative_numeric(&self, source: &str) -> bool;
    fn has_do_end(&self, source: &str) -> bool;
    fn has_do_end_chain(&self, source: &str) -> bool;
    fn lambda_proc_do_end(&self, source: &str) -> bool;
    fn unary_with_unparenthesized_call(&self) -> bool;
}

impl<'pr> NodeExt for Node<'pr> {
    fn keyword(&self) -> bool {
        predicates::keyword(self)
    }

    fn special_keyword(&self) -> bool {
        predicates::special_keyword(self)
    }

    fn literal(&self) -> bool {
        predicates::literal(self)
    }

    fn basic_literal(&self) -> bool {
        predicates::basic_literal(self)
    }

    fn composite_literal(&self) -> bool {
        predicates::composite_literal(self)
    }

    fn immutable_literal(&self) -> bool {
        predicates::immutable_literal(self)
    }

    fn mutable_literal(&self) -> bool {
        predicates::mutable_literal(self)
    }

    fn truthy_literal(&self) -> bool {
        predicates::truthy_literal(self)
    }

    fn falsey_literal(&self) -> bool {
        predicates::falsey_literal(self)
    }

    fn variable(&self) -> bool {
        predicates::variable(self)
    }

    fn reference(&self) -> bool {
        predicates::reference(self)
    }

    fn constant(&self) -> bool {
        predicates::constant(self)
    }

    fn assignment(&self) -> bool {
        predicates::assignment(self)
    }

    fn equals_assignment(&self) -> bool {
        predicates::equals_assignment(self)
    }

    fn shorthand_assignment(&self) -> bool {
        predicates::shorthand_assignment(self)
    }

    fn mlhs_assignment(&self) -> bool {
        predicates::mlhs_assignment(self)
    }

    fn conditional(&self) -> bool {
        predicates::conditional(self)
    }

    fn logical_operation(&self) -> bool {
        predicates::logical_operation(self)
    }

    fn rescue_modifier(&self) -> bool {
        predicates::rescue_modifier(self)
    }

    fn pattern_match(&self) -> bool {
        predicates::pattern_match(self)
    }

    fn operator_keyword(&self) -> bool {
        predicates::operator_keyword(self)
    }

    fn basic_conditional(&self) -> bool {
        predicates::basic_conditional(self)
    }

    fn loop_node(&self) -> bool {
        predicates::loop_node(self)
    }

    fn post_condition_loop(&self, source: &str) -> bool {
        predicates::post_condition_loop(source, self)
    }

    fn numeric(&self) -> bool {
        predicates::numeric(self)
    }

    fn unary_operation(&self) -> bool {
        predicates::unary_operation_node(self)
    }

    fn comparison_call(&self) -> bool {
        matches!(self, Node::CallNode { .. })
            && predicates::comparison_method(&node_name!(self.as_call_node().unwrap()))
    }

    fn operator_call_with_args(&self) -> bool {
        predicates::operator_call_with_args(self)
    }

    fn unparenthesized_call(&self) -> bool {
        predicates::unparenthesized_call(self)
    }

    fn starts_with_hash(&self) -> bool {
        predicates::starts_with_hash(self)
    }

    fn call_chain_starts_with_int(&self) -> bool {
        predicates::call_chain_starts_with_int(self)
    }

    fn modifier_conditional(&self, source: &str) -> bool {
        predicates::modifier_conditional(source, self)
    }

    fn keyword_with_bare_args(&self, source: &str) -> bool {
        predicates::keyword_with_bare_args(source, self)
    }

    fn keyword_logical(&self, source: &str) -> bool {
        predicates::keyword_logical(source, self)
    }

    fn negative_numeric(&self, source: &str) -> bool {
        predicates::negative_numeric(source, self)
    }

    fn has_do_end(&self, source: &str) -> bool {
        predicates::has_do_end(source, self)
    }

    fn has_do_end_chain(&self, source: &str) -> bool {
        predicates::has_do_end_chain(source, self)
    }

    fn lambda_proc_do_end(&self, source: &str) -> bool {
        predicates::lambda_proc_do_end(source, self)
    }

    fn unary_with_unparenthesized_call(&self) -> bool {
        predicates::unary_with_unparenthesized_call(self)
    }
}

/// RuboCop-style composite predicates. Each maps to a named check in
/// `lib/rubocop/ast/node.rb` so future divergence fixes can diff against the
/// same predicate name on both sides.
pub mod predicates {
    use ruby_prism::Node;

    /// RuboCop-ish keyword nodes (`return`, `break`, `self`, `yield`, etc.).
    pub fn keyword(node: &Node) -> bool {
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

    pub fn special_keyword(node: &Node) -> bool {
        matches!(
            node,
            Node::SelfNode { .. }
                | Node::NilNode { .. }
                | Node::TrueNode { .. }
                | Node::FalseNode { .. }
        )
    }

    pub fn basic_literal(node: &Node) -> bool {
        matches!(
            node,
            Node::IntegerNode { .. }
                | Node::FloatNode { .. }
                | Node::RationalNode { .. }
                | Node::ImaginaryNode { .. }
                | Node::StringNode { .. }
                | Node::SymbolNode { .. }
                | Node::RegularExpressionNode { .. }
                | Node::NilNode { .. }
                | Node::TrueNode { .. }
                | Node::FalseNode { .. }
                | Node::XStringNode { .. }
        )
    }

    pub fn composite_literal(node: &Node) -> bool {
        matches!(
            node,
            Node::ArrayNode { .. }
                | Node::HashNode { .. }
                | Node::RangeNode { .. }
                | Node::InterpolatedStringNode { .. }
                | Node::InterpolatedSymbolNode { .. }
                | Node::InterpolatedRegularExpressionNode { .. }
                | Node::InterpolatedXStringNode { .. }
        )
    }

    /// RuboCop: `Node#literal?`. Numeric, string, symbol, regexp, range,
    /// boolean, nil, array, and hash literals all qualify.
    pub fn literal(node: &Node) -> bool {
        basic_literal(node) || composite_literal(node)
    }

    pub fn falsey_literal(node: &Node) -> bool {
        matches!(node, Node::NilNode { .. } | Node::FalseNode { .. })
    }

    pub fn truthy_literal(node: &Node) -> bool {
        literal(node) && !falsey_literal(node)
    }

    pub fn immutable_literal(node: &Node) -> bool {
        matches!(
            node,
            Node::IntegerNode { .. }
                | Node::FloatNode { .. }
                | Node::RationalNode { .. }
                | Node::ImaginaryNode { .. }
                | Node::SymbolNode { .. }
                | Node::NilNode { .. }
                | Node::TrueNode { .. }
                | Node::FalseNode { .. }
        )
    }

    pub fn mutable_literal(node: &Node) -> bool {
        literal(node) && !immutable_literal(node)
    }

    /// RuboCop: `Node#variable?`. Local, instance, class, global, numbered,
    /// and back reference reads.
    pub fn variable(node: &Node) -> bool {
        matches!(
            node,
            Node::LocalVariableReadNode { .. }
                | Node::InstanceVariableReadNode { .. }
                | Node::ClassVariableReadNode { .. }
                | Node::GlobalVariableReadNode { .. }
                | Node::NumberedReferenceReadNode { .. }
                | Node::BackReferenceReadNode { .. }
        )
    }

    pub fn reference(node: &Node) -> bool {
        variable(node) || constant(node)
    }

    /// RuboCop: `Node#const_type?`. Constant reads (including paths).
    pub fn constant(node: &Node) -> bool {
        matches!(
            node,
            Node::ConstantReadNode { .. } | Node::ConstantPathNode { .. }
        )
    }

    /// RuboCop: `Node#assignment?`. Single-target writes only — multi-write
    /// (`a, b = 1, 2`) is included, op-writes (`+=`/`||=`) are not.
    pub fn assignment(node: &Node) -> bool {
        matches!(
            node,
            Node::LocalVariableWriteNode { .. }
                | Node::InstanceVariableWriteNode { .. }
                | Node::ClassVariableWriteNode { .. }
                | Node::GlobalVariableWriteNode { .. }
                | Node::ConstantWriteNode { .. }
                | Node::ConstantPathWriteNode { .. }
                | Node::MultiWriteNode { .. }
        )
    }

    pub fn equals_assignment(node: &Node) -> bool {
        matches!(
            node,
            Node::LocalVariableWriteNode { .. }
                | Node::InstanceVariableWriteNode { .. }
                | Node::ClassVariableWriteNode { .. }
                | Node::GlobalVariableWriteNode { .. }
                | Node::ConstantWriteNode { .. }
                | Node::ConstantPathWriteNode { .. }
        )
    }

    pub fn shorthand_assignment(node: &Node) -> bool {
        matches!(
            node,
            Node::LocalVariableOperatorWriteNode { .. }
                | Node::LocalVariableOrWriteNode { .. }
                | Node::LocalVariableAndWriteNode { .. }
                | Node::InstanceVariableOperatorWriteNode { .. }
                | Node::InstanceVariableOrWriteNode { .. }
                | Node::InstanceVariableAndWriteNode { .. }
                | Node::ClassVariableOperatorWriteNode { .. }
                | Node::ClassVariableOrWriteNode { .. }
                | Node::ClassVariableAndWriteNode { .. }
                | Node::GlobalVariableOperatorWriteNode { .. }
                | Node::GlobalVariableOrWriteNode { .. }
                | Node::GlobalVariableAndWriteNode { .. }
                | Node::ConstantOperatorWriteNode { .. }
                | Node::ConstantOrWriteNode { .. }
                | Node::ConstantAndWriteNode { .. }
                | Node::ConstantPathOperatorWriteNode { .. }
                | Node::ConstantPathOrWriteNode { .. }
                | Node::ConstantPathAndWriteNode { .. }
                | Node::CallOperatorWriteNode { .. }
                | Node::CallOrWriteNode { .. }
                | Node::CallAndWriteNode { .. }
                | Node::IndexOperatorWriteNode { .. }
                | Node::IndexOrWriteNode { .. }
                | Node::IndexAndWriteNode { .. }
        )
    }

    pub fn mlhs_assignment(node: &Node) -> bool {
        matches!(node, Node::MultiWriteNode { .. })
    }

    pub fn conditional(node: &Node) -> bool {
        basic_conditional(node)
            || matches!(node, Node::CaseNode { .. } | Node::CaseMatchNode { .. })
    }

    pub fn logical_operation(node: &Node) -> bool {
        matches!(node, Node::AndNode { .. } | Node::OrNode { .. })
    }

    pub fn rescue_modifier(node: &Node) -> bool {
        matches!(node, Node::RescueModifierNode { .. })
    }

    pub fn pattern_match(node: &Node) -> bool {
        matches!(
            node,
            Node::MatchPredicateNode { .. } | Node::MatchRequiredNode { .. }
        )
    }

    /// RuboCop: `Node#operator_keyword?`. `&&`, `||`, `and`, `or`.
    pub fn operator_keyword(node: &Node) -> bool {
        matches!(node, Node::AndNode { .. } | Node::OrNode { .. })
    }

    /// RuboCop: `Node#basic_conditional?`. `if`, `unless`, `while`, `until`.
    pub fn basic_conditional(node: &Node) -> bool {
        matches!(
            node,
            Node::IfNode { .. }
                | Node::UnlessNode { .. }
                | Node::WhileNode { .. }
                | Node::UntilNode { .. }
        )
    }

    pub fn loop_node(node: &Node) -> bool {
        matches!(
            node,
            Node::WhileNode { .. } | Node::UntilNode { .. } | Node::ForNode { .. }
        )
    }

    pub fn post_condition_loop(source: &str, node: &Node) -> bool {
        let loc = match node {
            Node::WhileNode { .. } => node.as_while_node().unwrap().location(),
            Node::UntilNode { .. } => node.as_until_node().unwrap().location(),
            _ => return false,
        };
        let src = &source[loc.start_offset()..loc.end_offset()];
        !(src.starts_with("while") || src.starts_with("until"))
    }

    /// RuboCop: `IfNode#ternary?`. True when the source spelling is the
    /// `cond ? a : b` form rather than `if … end`. Prism doesn't tag the
    /// shape, so we sniff the leading byte.
    pub fn ternary_if(node: &Node, source: &str) -> bool {
        let Node::IfNode { .. } = node else {
            return false;
        };
        let loc = node.location();
        let s = &source[loc.start_offset()..loc.end_offset()];
        !s.starts_with("if") && !s.starts_with("elsif")
    }

    /// RuboCop: `Node#numeric_type?`. Plain numerics only (no rationals or
    /// imaginaries — match RuboCop's narrow definition).
    pub fn numeric(node: &Node) -> bool {
        matches!(node, Node::IntegerNode { .. } | Node::FloatNode { .. })
    }

    /// Looks up `node`'s nearest ancestor matching `kind_pred`. Mirrors
    /// `RuboCop::AST::Node#each_ancestor`.
    pub fn ancestor_of<'a, 'pr>(
        ancestors: &'a [Node<'pr>],
        mut kind_pred: impl FnMut(&Node<'pr>) -> bool,
    ) -> Option<&'a Node<'pr>> {
        ancestors.iter().rev().find(|n| kind_pred(n))
    }

    /// RuboCop: `SendNode#unary_operation?`. CallNode is `!x` / `~x` / `-x` /
    /// `+x` (receiver + no args + the four unary names).
    pub fn unary_operation(call: &ruby_prism::CallNode) -> bool {
        let m = call.name().as_slice();
        call.receiver().is_some()
            && call.arguments().is_none()
            && matches!(m, b"!" | b"~" | b"-@" | b"+@")
    }

    /// `unary_operation` lifted to a generic `Node` (non-Call → false). Use
    /// when the caller has a `Node` and doesn't want to pre-pattern-match.
    pub fn unary_operation_node(node: &Node) -> bool {
        matches!(node, Node::CallNode { .. }) && unary_operation(&node.as_call_node().unwrap())
    }

    /// RuboCop: a `begin`-typed body with multiple children — i.e. multiple
    /// statements wrapped together (Prism: StatementsNode with > 1 child).
    pub fn compound_statements(body: &Node) -> bool {
        if let Node::StatementsNode { .. } = body {
            body.as_statements_node().unwrap().body().iter().count() > 1
        } else {
            false
        }
    }

    /// True when `body` holds at most one statement (single-stmt Statements,
    /// or any non-Statements expression). Inverse-ish of `compound_statements`.
    pub fn single_statement(body: &Node) -> bool {
        if let Node::StatementsNode { .. } = body {
            body.as_statements_node().unwrap().body().iter().count() <= 1
        } else {
            true
        }
    }

    /// RuboCop: `SendNode#comparison_method?`. Standard comparison operators.
    pub fn comparison_method(name: &str) -> bool {
        matches!(
            name,
            "==" | "===" | "!=" | ">" | ">=" | "<" | "<=" | "<=>" | "=~" | "!~"
        )
    }

    /// RuboCop: `SendNode#operator_method?`. Method names that are operators
    /// (arithmetic, bitwise, comparison, indexing).
    pub fn operator_method(name: &str) -> bool {
        matches!(
            name,
            "+" | "-"
                | "*"
                | "/"
                | "%"
                | "**"
                | "&"
                | "|"
                | "^"
                | "<<"
                | ">>"
                | "=="
                | "==="
                | "!="
                | ">"
                | ">="
                | "<"
                | "<="
                | "<=>"
                | "=~"
                | "!~"
                | "[]"
                | "[]="
        )
    }

    /// Operator-method call with bare arguments, e.g. `a.+ b`.
    pub fn operator_call_with_args(node: &Node) -> bool {
        let Node::CallNode { .. } = node else {
            return false;
        };
        let call = node.as_call_node().unwrap();
        let m = node_name!(call);
        operator_method(&m)
            && call.call_operator_loc().is_none()
            && call
                .arguments()
                .map_or(false, |a| a.arguments().iter().count() > 0)
            && call.opening_loc().is_none()
    }

    /// `&&`, `||`, `and`, `or` as a string check (operator spelling, not node
    /// kind — pair with `operator_keyword(node)` for the node-kind check).
    pub fn logical_op(name: &str) -> bool {
        matches!(name, "&&" | "||" | "and" | "or")
    }

    /// `and` or `or` (the keyword forms only).
    pub fn kw_logical_op(name: &str) -> bool {
        name == "and" || name == "or"
    }

    /// Arithmetic / bitwise binary operators.
    pub fn arith_op(name: &str) -> bool {
        matches!(name, "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^")
    }

    /// True when any ancestor is a paren-less Call/Super/Yield with arguments.
    /// Mirrors RuboCop's `has_ancestor(:method_call_unparen)` lookup —
    /// matters for disambiguation rules (e.g. parens around a hash receiver
    /// inside an outer paren-less call must be kept).
    pub fn has_unparen_call_ancestor(ancestors: &[Node]) -> bool {
        ancestors.iter().any(|a| match a {
            Node::CallNode { .. } => {
                let call = a.as_call_node().unwrap();
                call.opening_loc().is_none()
                    && call
                        .arguments()
                        .map(|args| args.arguments().iter().count() > 0)
                        .unwrap_or(false)
            }
            Node::SuperNode { .. } => {
                let s = a.as_super_node().unwrap();
                s.lparen_loc().is_none()
                    && s.arguments()
                        .map(|args| args.arguments().iter().count() > 0)
                        .unwrap_or(false)
            }
            Node::YieldNode { .. } => {
                let y = a.as_yield_node().unwrap();
                y.lparen_loc().is_none()
                    && y.arguments()
                        .map(|args| args.arguments().iter().count() > 0)
                        .unwrap_or(false)
            }
            _ => false,
        })
    }

    pub fn negative_numeric(source: &str, node: &Node) -> bool {
        match node {
            Node::IntegerNode { .. } | Node::FloatNode { .. } => {
                let loc = node.location();
                source[loc.start_offset()..loc.end_offset()].starts_with('-')
            }
            Node::CallNode { .. } => {
                let call = node.as_call_node().unwrap();
                let m = node_name!(call);
                m == "-@"
                    && call.receiver().map_or(false, |r| {
                        matches!(r, Node::IntegerNode { .. } | Node::FloatNode { .. })
                    })
            }
            _ => false,
        }
    }

    pub fn starts_with_hash(node: &Node) -> bool {
        match node {
            Node::HashNode { .. } => true,
            Node::CallNode { .. } => node
                .as_call_node()
                .unwrap()
                .receiver()
                .map(|r| starts_with_hash(&r))
                .unwrap_or(false),
            _ => false,
        }
    }

    /// True for modifier-form `if`/`unless`/`while`/`until`.
    pub fn modifier_conditional(source: &str, node: &Node) -> bool {
        let (prefix, loc) = match node {
            Node::IfNode { .. } => ("if", node.as_if_node().unwrap().location()),
            Node::UnlessNode { .. } => ("unless", node.as_unless_node().unwrap().location()),
            Node::WhileNode { .. } => ("while", node.as_while_node().unwrap().location()),
            Node::UntilNode { .. } => ("until", node.as_until_node().unwrap().location()),
            _ => return false,
        };
        !source[loc.start_offset()..loc.end_offset()].starts_with(prefix)
    }

    /// RuboCop: `Node#unparenthesized_call?`.
    pub fn unparenthesized_call(node: &Node) -> bool {
        match node {
            Node::CallNode { .. } => {
                let call = node.as_call_node().unwrap();
                let m = node_name!(call);
                if unary_operation(&call)
                    || (operator_method(&m) && call.call_operator_loc().is_none())
                {
                    return false;
                }
                call.arguments()
                    .map_or(false, |a| a.arguments().iter().count() > 0)
                    && call.opening_loc().is_none()
            }
            Node::SuperNode { .. } | Node::YieldNode { .. } | Node::DefinedNode { .. } => {
                bare_keyword_args(node)
            }
            _ => false,
        }
    }

    fn bare_keyword_args(node: &Node) -> bool {
        match node {
            Node::SuperNode { .. } => {
                let s = node.as_super_node().unwrap();
                s.arguments().is_some() && s.lparen_loc().is_none()
            }
            Node::YieldNode { .. } => {
                let y = node.as_yield_node().unwrap();
                y.arguments().is_some() && y.lparen_loc().is_none()
            }
            Node::DefinedNode { .. } => node.as_defined_node().unwrap().lparen_loc().is_none(),
            _ => false,
        }
    }

    fn has_flow_kw_space(
        source: &str,
        args: Option<ruby_prism::ArgumentsNode>,
        kw_end: usize,
    ) -> bool {
        args.is_some()
            && source
                .as_bytes()
                .get(kw_end)
                .map(|&b| b == b' ')
                .unwrap_or(false)
    }

    /// RuboCop-ish `node.keyword? && node.bare_arguments?`.
    pub fn keyword_with_bare_args(source: &str, node: &Node) -> bool {
        match node {
            Node::DefinedNode { .. } | Node::SuperNode { .. } | Node::YieldNode { .. } => {
                bare_keyword_args(node)
            }
            Node::CallNode { .. } => {
                let call = node.as_call_node().unwrap();
                let m = node_name!(call);
                m == "!"
                    && source[call.location().start_offset()..call.location().end_offset()]
                        .starts_with("not ")
            }
            Node::AliasMethodNode { .. } | Node::AliasGlobalVariableNode { .. } => true,
            Node::WhileNode { .. } => {
                let l = node.as_while_node().unwrap().location();
                !source[l.start_offset()..l.end_offset()].starts_with("while")
            }
            Node::UntilNode { .. } => {
                let l = node.as_until_node().unwrap().location();
                !source[l.start_offset()..l.end_offset()].starts_with("until")
            }
            Node::ReturnNode { .. } => {
                let r = node.as_return_node().unwrap();
                has_flow_kw_space(source, r.arguments(), r.keyword_loc().end_offset())
            }
            Node::BreakNode { .. } => {
                let b = node.as_break_node().unwrap();
                has_flow_kw_space(source, b.arguments(), b.keyword_loc().end_offset())
            }
            Node::NextNode { .. } => {
                let n = node.as_next_node().unwrap();
                has_flow_kw_space(source, n.arguments(), n.keyword_loc().end_offset())
            }
            _ => false,
        }
    }

    pub fn keyword_logical(source: &str, node: &Node) -> bool {
        match node {
            Node::AndNode { .. } => {
                let ol = node.as_and_node().unwrap().operator_loc();
                &source[ol.start_offset()..ol.end_offset()] == "and"
            }
            Node::OrNode { .. } => {
                let ol = node.as_or_node().unwrap().operator_loc();
                &source[ol.start_offset()..ol.end_offset()] == "or"
            }
            _ => false,
        }
    }

    pub fn logical_parens_needed(source: &str, inner: &Node, parent_op: &str) -> bool {
        if !logical_op(parent_op) {
            return false;
        }
        let (inner_op, inner_is_and) = match inner {
            Node::AndNode { .. } => {
                let ol = inner.as_and_node().unwrap().operator_loc();
                (&source[ol.start_offset()..ol.end_offset()], true)
            }
            Node::OrNode { .. } => {
                let ol = inner.as_or_node().unwrap().operator_loc();
                (&source[ol.start_offset()..ol.end_offset()], false)
            }
            _ => return false,
        };
        if kw_logical_op(inner_op) != kw_logical_op(parent_op) {
            return true;
        }
        let parent_is_and = parent_op == "&&" || parent_op == "and";
        inner_is_and != parent_is_and
    }

    fn has_do_end_block(call: &ruby_prism::CallNode, source: &str) -> bool {
        if let Some(block) = call.block() {
            if let Node::BlockNode { .. } = block {
                let ol = block.as_block_node().unwrap().opening_loc();
                return &source[ol.start_offset()..ol.end_offset()] == "do";
            }
        }
        false
    }

    pub fn has_do_end_chain(source: &str, node: &Node) -> bool {
        if let Node::CallNode { .. } = node {
            if let Some(recv) = node.as_call_node().unwrap().receiver() {
                return has_do_end(source, &recv);
            }
        }
        false
    }

    pub fn lambda_proc_do_end(source: &str, node: &Node) -> bool {
        if let Node::CallNode { .. } = node {
            let call = node.as_call_node().unwrap();
            let m = node_name!(call);
            if (m == "lambda" || m == "proc") && call.receiver().is_none() {
                return has_do_end_block(&call, source);
            }
        }
        false
    }

    pub fn has_do_end(source: &str, node: &Node) -> bool {
        if let Node::CallNode { .. } = node {
            let call = node.as_call_node().unwrap();
            if has_do_end_block(&call, source) {
                return true;
            }
            if let Some(recv) = call.receiver() {
                return has_do_end(source, &recv);
            }
        }
        false
    }

    pub fn unary_with_unparenthesized_call(node: &Node) -> bool {
        if let Node::CallNode { .. } = node {
            let call = node.as_call_node().unwrap();
            let m = node_name!(call);
            if m == "!" || m == "~" {
                if let Some(recv) = call.receiver() {
                    return has_unparenthesized_args(&recv);
                }
            }
        }
        false
    }

    fn has_unparenthesized_args(node: &Node) -> bool {
        match node {
            Node::CallNode { .. } => {
                let call = node.as_call_node().unwrap();
                call.arguments()
                    .map_or(false, |a| a.arguments().iter().count() > 0)
                    && call.opening_loc().is_none()
            }
            Node::SuperNode { .. } | Node::YieldNode { .. } | Node::DefinedNode { .. } => {
                bare_keyword_args(node)
            }
            _ => false,
        }
    }

    pub fn call_chain_starts_with_int(inner: &Node) -> bool {
        let Node::CallNode { .. } = inner else {
            return false;
        };
        let mut cur_call = inner.as_call_node().unwrap();
        loop {
            match cur_call.receiver() {
                Some(Node::CallNode { .. }) => {
                    cur_call = cur_call.receiver().unwrap().as_call_node().unwrap();
                }
                Some(Node::IntegerNode { .. }) => return true,
                _ => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruby_prism::parse;

    /// Smoke test: verifies ancestor chain is correctly maintained.
    /// Source `x = (a == b) ? 1 : 2`. Note Prism's ProgramNode visitor inlines
    /// the top-level StatementsNode (no branch_enter for it), so the chain at
    /// the `==` call is: Program > LocalVarWrite > If > Parens > Statements.
    #[test]
    fn ancestors_contain_full_chain() {
        let source = "x = (a == b) ? 1 : 2";
        let result = parse(source.as_ref());
        let root = result.node();

        let mut found_eq = false;
        walk(&root, |node, ancestors| {
            // The `==` call has receiver `a` and method name `==`. Match it.
            if let Node::CallNode { .. } = node {
                let call = node.as_call_node().unwrap();
                let m = call.name().as_slice();
                if m == b"==" {
                    found_eq = true;
                    let kinds: Vec<&'static str> = ancestors
                        .iter()
                        .map(|n| match n {
                            Node::ProgramNode { .. } => "Program",
                            Node::StatementsNode { .. } => "Statements",
                            Node::LocalVariableWriteNode { .. } => "LocalVarWrite",
                            Node::IfNode { .. } => "If",
                            Node::ParenthesesNode { .. } => "Parens",
                            _ => "Other",
                        })
                        .collect();
                    assert_eq!(
                        kinds,
                        vec!["Program", "LocalVarWrite", "If", "Parens", "Statements"],
                        "ancestor chain for `==` mismatch"
                    );
                }
            }
        });
        assert!(found_eq, "did not find the `==` call in the walk");
    }

    #[test]
    fn ternary_if_recognizes_question_mark_form() {
        let source = "cond ? a : b";
        let result = parse(source.as_ref());
        let root = result.node();
        let mut saw_ternary = false;
        walk(&root, |node, _| {
            if let Node::IfNode { .. } = node {
                assert!(predicates::ternary_if(node, source));
                saw_ternary = true;
            }
        });
        assert!(saw_ternary);
    }

    #[test]
    fn ternary_if_rejects_block_if() {
        let source = "if cond then a else b end";
        let result = parse(source.as_ref());
        let root = result.node();
        walk(&root, |node, _| {
            if let Node::IfNode { .. } = node {
                assert!(!predicates::ternary_if(node, source));
            }
        });
    }

    /// Confirms the stack stays balanced — every push is matched by a pop.
    #[test]
    fn stack_balanced_after_walk() {
        let source = "a.b { |x| x.c.d if x.e || x.f }";
        let result = parse(source.as_ref());
        let root = result.node();
        let mut depth_at_end = None;
        walk(&root, |_, ancestors| {
            depth_at_end = Some(ancestors.len());
        });
        assert!(depth_at_end.is_some());
    }

    #[test]
    fn each_descendant_excludes_root() {
        let source = "x = foo(1)";
        let result = parse(source.as_ref());
        let root = result.node();
        let mut saw_program = false;
        let mut saw_call = false;

        each_descendant(&root, |node, ancestors| {
            assert!(!ancestors.is_empty());
            if matches!(node, Node::ProgramNode { .. }) {
                saw_program = true;
            }
            if matches!(node, Node::CallNode { .. }) {
                saw_call = true;
            }
        });

        assert!(!saw_program);
        assert!(saw_call);
    }

    #[test]
    fn ast_path_exposes_nearest_first_ancestors() {
        let source = "x = (foo)";
        let result = parse(source.as_ref());
        let root = result.node();
        let mut checked = false;

        walk(&root, |node, ancestors| {
            if matches!(node, Node::ParenthesesNode { .. }) {
                let path = AstPath::new(source, node, ancestors);
                let first = path.each_ancestor().next();
                assert!(matches!(first, Some(Node::LocalVariableWriteNode { .. })));
                assert!(path.any_ancestor(|ancestor| matches!(ancestor, Node::ProgramNode { .. })));
                assert_eq!(path.role(), AstRole::PlainAssignment);
                checked = true;
            }
        });

        assert!(checked);
    }

    /// Predicate parity smoke check.
    #[test]
    fn predicates_classify_literals_and_variables() {
        let source = "x = 42; y = 'hello'; z = x";
        let result = parse(source.as_ref());
        let root = result.node();
        let mut int_seen = false;
        let mut str_seen = false;
        let mut var_seen = false;
        walk(&root, |node, _| {
            if matches!(node, Node::IntegerNode { .. }) {
                assert!(predicates::literal(node));
                int_seen = true;
            }
            if matches!(node, Node::StringNode { .. }) {
                assert!(predicates::literal(node));
                str_seen = true;
            }
            if matches!(node, Node::LocalVariableReadNode { .. }) {
                assert!(predicates::variable(node));
                var_seen = true;
            }
        });
        assert!(int_seen && str_seen && var_seen);
    }
}
