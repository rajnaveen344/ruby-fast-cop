//! RuboCop-style parent-slot inspection for path-aware AST walks.
//!
//! `AstPath` answers parent-shape questions of the form RuboCop expresses as
//! `parent.if_type? && parent.condition == node`. Each "slot" method
//! re-pattern-matches the parent on demand — same idiom as RuboCop's Ruby.
//!
//! Transparent wrappers (`StatementsNode`, `ArgumentsNode`, `ElseNode`) can be
//! skipped so the effective parent matches what RuboCop cops usually see.

use crate::ast::predicates as pred;
use ruby_prism::Node;

/// Effective slot occupied by the current node in its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstRole {
    CallReceiver,
    CallArg,
    MethodCallUnparen,
    KeywordCall,
    BinaryOp,
    ExponentBase,
    ExponentPower,
    UnaryOpOperand,
    Condition,
    TernaryCondition,
    TernaryBranch,
    CaseCondition,
    DefBody,
    EndlessMethodBody,
    BlockBody,
    PlainAssignment,
    OpAssignment,
    FlowControl,
    Splat,
    Array,
    Hash,
    RangeOperand,
    Interpolation,
    PinExpression,
    Other,
}

/// Path context for a node currently being inspected by `ast::walk`.
///
/// The context answers common parent-slot questions such as "is this node the
/// receiver of a call?", "is it a condition?", or "is it the first argument?".
/// It avoids permanent parent pointers while still giving cops RuboCop-like
/// `node.parent` / `node.each_ancestor` ergonomics during traversal.
pub struct AstPath<'pr, 'a> {
    node: &'a Node<'pr>,
    parent: Option<&'a Node<'pr>>,
    ancestors: &'a [Node<'pr>],
    src: &'a str,
    pub has_unparen_call_ancestor: bool,
}

impl<'pr, 'a> AstPath<'pr, 'a> {
    pub fn new(src: &'a str, node: &'a Node<'pr>, ancestors: &'a [Node<'pr>]) -> Self {
        Self::from_ancestors(src, node, ancestors)
    }

    pub fn from_ancestors(src: &'a str, node: &'a Node<'pr>, ancestors: &'a [Node<'pr>]) -> Self {
        let parent = ancestors.iter().rev().find(|a| {
            !matches!(
                a,
                Node::StatementsNode { .. } | Node::ArgumentsNode { .. } | Node::ElseNode { .. }
            )
        });
        Self {
            node,
            parent,
            ancestors,
            src,
            has_unparen_call_ancestor: pred::has_unparen_call_ancestor(ancestors),
        }
    }

    pub fn parent(&self) -> Option<&'a Node<'pr>> {
        self.parent
    }

    /// Ancestors from root to immediate parent, matching the order supplied by
    /// `ast::walk`.
    pub fn ancestors(&self) -> &'a [Node<'pr>] {
        self.ancestors
    }

    /// Ancestors from immediate parent back to root, matching RuboCop's
    /// nearest-first `each_ancestor` ergonomics.
    pub fn each_ancestor(&self) -> impl Iterator<Item = &'a Node<'pr>> + '_ {
        self.ancestors.iter().rev()
    }

    pub fn any_ancestor(&self, mut pred: impl FnMut(&Node<'pr>) -> bool) -> bool {
        self.each_ancestor().any(|ancestor| pred(ancestor))
    }

    pub fn role(&self) -> AstRole {
        if self.is_call_receiver() {
            AstRole::CallReceiver
        } else if self.is_call_arg() {
            AstRole::CallArg
        } else if self.is_method_call_unparen() {
            AstRole::MethodCallUnparen
        } else if self.is_keyword_call() {
            AstRole::KeywordCall
        } else if self.is_binary_op() {
            AstRole::BinaryOp
        } else if self.is_exponent_base() {
            AstRole::ExponentBase
        } else if self.is_exponent_power() {
            AstRole::ExponentPower
        } else if self.is_unary_op_operand() {
            AstRole::UnaryOpOperand
        } else if self.is_condition() {
            AstRole::Condition
        } else if self.is_ternary_condition() {
            AstRole::TernaryCondition
        } else if self.is_ternary_branch() {
            AstRole::TernaryBranch
        } else if self.is_case_condition() {
            AstRole::CaseCondition
        } else if self.is_def_body() {
            AstRole::DefBody
        } else if self.is_endless_method_body() {
            AstRole::EndlessMethodBody
        } else if self.is_block_body() {
            AstRole::BlockBody
        } else if self.is_plain_assignment() {
            AstRole::PlainAssignment
        } else if self.is_op_assignment() {
            AstRole::OpAssignment
        } else if self.is_flow_control() {
            AstRole::FlowControl
        } else if self.is_splat() {
            AstRole::Splat
        } else if self.is_array() {
            AstRole::Array
        } else if self.is_hash() {
            AstRole::Hash
        } else if self.is_range_operand() {
            AstRole::RangeOperand
        } else if self.is_interpolation() {
            AstRole::Interpolation
        } else if self.is_pin_expression() {
            AstRole::PinExpression
        } else {
            AstRole::Other
        }
    }

    pub fn has_role(&self, role: AstRole) -> bool {
        self.role() == role
    }

    pub fn condition_role(&self) -> bool {
        matches!(
            self.role(),
            AstRole::Condition | AstRole::TernaryCondition | AstRole::CaseCondition
        )
    }

    pub fn call_argument_role(&self) -> bool {
        matches!(
            self.role(),
            AstRole::CallArg | AstRole::MethodCallUnparen | AstRole::KeywordCall
        )
    }

    pub fn assignment_role(&self) -> bool {
        matches!(
            self.role(),
            AstRole::PlainAssignment | AstRole::OpAssignment
        )
    }

    fn node_offsets(&self) -> (usize, usize) {
        let l = self.node.location();
        (l.start_offset(), l.end_offset())
    }

    fn loc_matches_node(&self, l: ruby_prism::Location) -> bool {
        let (ps, pe) = self.node_offsets();
        l.start_offset() == ps && l.end_offset() == pe
    }

    fn node_is_arg_of(&self, args: Option<ruby_prism::ArgumentsNode<'pr>>) -> bool {
        args.map(|a| {
            a.arguments()
                .iter()
                .any(|arg| self.loc_matches_node(arg.location()))
        })
        .unwrap_or(false)
    }

    /// Parens fills the receiver slot of a non-operator method call.
    pub fn is_call_receiver(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let Node::CallNode { .. } = parent else {
            return false;
        };
        let call = parent.as_call_node().unwrap();
        let Some(recv) = call.receiver() else {
            return false;
        };
        if !self.loc_matches_node(recv.location()) {
            return false;
        }
        !pred::operator_method(&node_name!(call))
    }

    /// Parens is an arg of a parenthesized call (CallNode with `(`, or
    /// Super/Yield with `lparen`). Excludes operator-method calls.
    pub fn is_call_arg(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        match parent {
            Node::CallNode { .. } => {
                let call = parent.as_call_node().unwrap();
                if call.opening_loc().is_none() {
                    return false;
                }
                if pred::operator_method(&node_name!(call)) {
                    return false;
                }
                self.node_is_arg_of(call.arguments())
            }
            Node::SuperNode { .. } => {
                let s = parent.as_super_node().unwrap();
                s.lparen_loc().is_some() && self.node_is_arg_of(s.arguments())
            }
            Node::YieldNode { .. } => {
                let y = parent.as_yield_node().unwrap();
                y.lparen_loc().is_some() && self.node_is_arg_of(y.arguments())
            }
            _ => false,
        }
    }

    /// Parens is an arg of an unparenthesized non-operator call.
    pub fn is_method_call_unparen(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let Node::CallNode { .. } = parent else {
            return false;
        };
        let call = parent.as_call_node().unwrap();
        if call.opening_loc().is_some() {
            return false;
        }
        if pred::operator_method(&node_name!(call)) {
            return false;
        }
        self.node_is_arg_of(call.arguments())
    }

    /// Parent is paren-less Super/Yield (with or without args).
    pub fn is_keyword_call(&self) -> bool {
        match self.parent {
            Some(Node::SuperNode { .. }) => self
                .parent
                .unwrap()
                .as_super_node()
                .unwrap()
                .lparen_loc()
                .is_none(),
            Some(Node::YieldNode { .. }) => self
                .parent
                .unwrap()
                .as_yield_node()
                .unwrap()
                .lparen_loc()
                .is_none(),
            _ => false,
        }
    }

    /// Parens is an operand of And/Or, or of an operator-method call other
    /// than `**` (for which see `is_exponent_*`).
    pub fn is_binary_op(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        match parent {
            Node::AndNode { .. } | Node::OrNode { .. } => true,
            Node::CallNode { .. } => {
                let call = parent.as_call_node().unwrap();
                let m = node_name!(call);
                if !pred::operator_method(&m) || m.as_ref() == "**" {
                    return false;
                }
                if let Some(recv) = call.receiver() {
                    if self.loc_matches_node(recv.location()) {
                        return true;
                    }
                }
                self.node_is_arg_of(call.arguments())
            }
            _ => false,
        }
    }

    /// Operator-spelling for And/Or/CallNode-operator parents. None elsewhere.
    pub fn operator(&self) -> Option<String> {
        let parent = self.parent?;
        match parent {
            Node::AndNode { .. } => {
                let ol = parent.as_and_node().unwrap().operator_loc();
                Some(self.src[ol.start_offset()..ol.end_offset()].to_string())
            }
            Node::OrNode { .. } => {
                let ol = parent.as_or_node().unwrap().operator_loc();
                Some(self.src[ol.start_offset()..ol.end_offset()].to_string())
            }
            Node::CallNode { .. } => Some(node_name!(parent.as_call_node().unwrap()).to_string()),
            _ => None,
        }
    }

    /// Parens is the receiver of a `**` call.
    pub fn is_exponent_base(&self) -> bool {
        let Some(Node::CallNode { .. }) = self.parent else {
            return false;
        };
        let call = self.parent.unwrap().as_call_node().unwrap();
        if node_name!(call).as_ref() != "**" {
            return false;
        }
        let Some(recv) = call.receiver() else {
            return false;
        };
        self.loc_matches_node(recv.location())
    }

    /// Parens is the (sole) arg of a `**` call.
    pub fn is_exponent_power(&self) -> bool {
        let Some(Node::CallNode { .. }) = self.parent else {
            return false;
        };
        let call = self.parent.unwrap().as_call_node().unwrap();
        if node_name!(call).as_ref() != "**" {
            return false;
        }
        self.node_is_arg_of(call.arguments())
    }

    /// Parens is the receiver of a unary `!` / `~` / `-` / `+`.
    pub fn is_unary_op_operand(&self) -> bool {
        let Some(Node::CallNode { .. }) = self.parent else {
            return false;
        };
        let call = self.parent.unwrap().as_call_node().unwrap();
        if !pred::unary_operation(&call) {
            return false;
        }
        let Some(recv) = call.receiver() else {
            return false;
        };
        self.loc_matches_node(recv.location())
    }

    /// Parens is the predicate of an If/Unless/While/Until in *block* form
    /// (not a ternary `cond ? a : b`).
    pub fn is_condition(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        match parent {
            Node::IfNode { .. } => {
                if self.if_parent_is_ternary() {
                    return false;
                }
                let n = parent.as_if_node().unwrap();
                self.loc_matches_node(n.predicate().location())
            }
            Node::UnlessNode { .. } => {
                let n = parent.as_unless_node().unwrap();
                self.loc_matches_node(n.predicate().location())
            }
            Node::WhileNode { .. } => {
                let n = parent.as_while_node().unwrap();
                self.loc_matches_node(n.predicate().location())
            }
            Node::UntilNode { .. } => {
                let n = parent.as_until_node().unwrap();
                self.loc_matches_node(n.predicate().location())
            }
            _ => false,
        }
    }

    fn if_parent_is_ternary(&self) -> bool {
        let Some(Node::IfNode { .. }) = self.parent else {
            return false;
        };
        let n = self.parent.unwrap().as_if_node().unwrap();
        let l = n.location();
        let s = &self.src[l.start_offset()..l.end_offset()];
        !s.starts_with("if") && !s.starts_with("elsif")
    }

    /// Parens is the predicate of a ternary `cond ? a : b`.
    pub fn is_ternary_condition(&self) -> bool {
        if !self.if_parent_is_ternary() {
            return false;
        }
        let n = self.parent.unwrap().as_if_node().unwrap();
        self.loc_matches_node(n.predicate().location())
    }

    /// Parens fills a then/else branch of a ternary (not the condition).
    pub fn is_ternary_branch(&self) -> bool {
        self.if_parent_is_ternary() && !self.is_ternary_condition()
    }

    pub fn is_case_condition(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let predicate = match parent {
            Node::CaseNode { .. } => parent.as_case_node().unwrap().predicate(),
            Node::CaseMatchNode { .. } => parent.as_case_match_node().unwrap().predicate(),
            _ => return false,
        };
        let Some(p) = predicate else {
            return false;
        };
        self.loc_matches_node(p.location())
    }

    fn def_body_kind(&self) -> Option<bool> {
        // Some(true) = endless `def f = body`; Some(false) = block-form def
        // body. None = not a def-body slot.
        let Some(Node::DefNode { .. }) = self.parent else {
            return None;
        };
        let n = self.parent.unwrap().as_def_node().unwrap();
        let body = n.body()?;
        if !self.loc_matches_node(body.location()) {
            return None;
        }
        let endless = n.end_keyword_loc().is_none() && n.equal_loc().is_some();
        Some(endless)
    }

    pub fn is_def_body(&self) -> bool {
        self.def_body_kind() == Some(false)
    }
    pub fn is_endless_method_body(&self) -> bool {
        self.def_body_kind() == Some(true)
    }

    /// Parens is a single-statement Block/Lambda body.
    pub fn is_block_body(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let body = match parent {
            Node::BlockNode { .. } => parent.as_block_node().unwrap().body(),
            Node::LambdaNode { .. } => parent.as_lambda_node().unwrap().body(),
            _ => return false,
        };
        let Some(body) = body else {
            return false;
        };
        if !self.loc_matches_node(body.location()) {
            return false;
        }
        pred::single_statement(&body)
    }

    /// Plain (non-op) assignment: `x = (...)`, `@x = (...)`, etc.
    pub fn is_plain_assignment(&self) -> bool {
        matches!(
            self.parent,
            Some(Node::LocalVariableWriteNode { .. })
                | Some(Node::InstanceVariableWriteNode { .. })
                | Some(Node::ClassVariableWriteNode { .. })
                | Some(Node::GlobalVariableWriteNode { .. })
                | Some(Node::ConstantWriteNode { .. })
        )
    }

    /// Op-assignment: `x += (...)`, `x ||= (...)`, `x &&= (...)`.
    pub fn is_op_assignment(&self) -> bool {
        matches!(
            self.parent,
            Some(Node::LocalVariableOperatorWriteNode { .. })
                | Some(Node::LocalVariableOrWriteNode { .. })
                | Some(Node::LocalVariableAndWriteNode { .. })
                | Some(Node::InstanceVariableOperatorWriteNode { .. })
                | Some(Node::InstanceVariableOrWriteNode { .. })
                | Some(Node::InstanceVariableAndWriteNode { .. })
                | Some(Node::ClassVariableOperatorWriteNode { .. })
                | Some(Node::ClassVariableOrWriteNode { .. })
                | Some(Node::ClassVariableAndWriteNode { .. })
                | Some(Node::GlobalVariableOperatorWriteNode { .. })
                | Some(Node::GlobalVariableOrWriteNode { .. })
                | Some(Node::GlobalVariableAndWriteNode { .. })
                | Some(Node::ConstantOperatorWriteNode { .. })
                | Some(Node::ConstantOrWriteNode { .. })
                | Some(Node::ConstantAndWriteNode { .. })
                | Some(Node::ConstantPathOperatorWriteNode { .. })
                | Some(Node::ConstantPathOrWriteNode { .. })
                | Some(Node::ConstantPathAndWriteNode { .. })
                | Some(Node::CallOperatorWriteNode { .. })
                | Some(Node::CallOrWriteNode { .. })
                | Some(Node::CallAndWriteNode { .. })
                | Some(Node::IndexOperatorWriteNode { .. })
                | Some(Node::IndexOrWriteNode { .. })
                | Some(Node::IndexAndWriteNode { .. })
        )
    }

    pub fn is_assignment(&self) -> bool {
        self.is_plain_assignment() || self.is_op_assignment()
    }

    pub fn is_flow_control(&self) -> bool {
        matches!(
            self.parent,
            Some(Node::ReturnNode { .. })
                | Some(Node::BreakNode { .. })
                | Some(Node::NextNode { .. })
        )
    }

    pub fn is_flow_control_or_keyword_call(&self) -> bool {
        self.is_flow_control() || self.is_keyword_call()
    }

    pub fn is_splat(&self) -> bool {
        matches!(
            self.parent,
            Some(Node::SplatNode { .. }) | Some(Node::AssocSplatNode { .. })
        )
    }

    pub fn is_array(&self) -> bool {
        matches!(self.parent, Some(Node::ArrayNode { .. }))
    }

    pub fn is_hash(&self) -> bool {
        matches!(
            self.parent,
            Some(Node::HashNode { .. })
                | Some(Node::KeywordHashNode { .. })
                | Some(Node::AssocNode { .. })
        )
    }

    pub fn is_array_or_hash(&self) -> bool {
        self.is_array() || self.is_hash()
    }

    pub fn is_range_operand(&self) -> bool {
        matches!(self.parent, Some(Node::RangeNode { .. }))
    }

    pub fn is_interpolation(&self) -> bool {
        matches!(self.parent, Some(Node::EmbeddedStatementsNode { .. }))
    }

    pub fn is_pin_expression(&self) -> bool {
        matches!(self.parent, Some(Node::PinnedExpressionNode { .. }))
    }

    pub fn is_rescue_modifier_restricted_context(&self) -> bool {
        self.condition_role() || self.is_array_or_hash() || self.is_ternary_branch()
    }

    pub fn is_pattern_match_restricted_context(&self) -> bool {
        self.is_call_arg()
            || self.is_binary_op()
            || self.assignment_role()
            || self.is_endless_method_body()
    }

    pub fn is_do_end_chain_context(&self) -> bool {
        self.is_method_call_unparen()
            || self.is_hash()
            || self.is_plain_assignment()
            || self.is_other()
    }

    /// Total args in the parent call/super/yield, regardless of paren-ness.
    pub fn arg_count(&self) -> usize {
        let Some(parent) = self.parent else {
            return 0;
        };
        let args = match parent {
            Node::CallNode { .. } => parent.as_call_node().unwrap().arguments(),
            Node::SuperNode { .. } => parent.as_super_node().unwrap().arguments(),
            Node::YieldNode { .. } => parent.as_yield_node().unwrap().arguments(),
            _ => return 0,
        };
        args.map(|a| a.arguments().iter().count()).unwrap_or(0)
    }

    pub fn is_first_arg(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let args = match parent {
            Node::CallNode { .. } => parent.as_call_node().unwrap().arguments(),
            Node::SuperNode { .. } => parent.as_super_node().unwrap().arguments(),
            Node::YieldNode { .. } => parent.as_yield_node().unwrap().arguments(),
            _ => return false,
        };
        let Some(args) = args else {
            return false;
        };
        match args.arguments().iter().next() {
            Some(first) => self.loc_matches_node(first.location()),
            None => false,
        }
    }

    /// Catch-all "none of the recognized slots fits." Used by the do/end-
    /// chain rule which permits the chain in unstructured slots.
    pub fn is_other(&self) -> bool {
        self.role() == AstRole::Other
    }

    /// True when the parent call/super/yield uses parentheses around its args.
    pub fn call_has_parens(&self) -> bool {
        match self.parent {
            Some(Node::CallNode { .. }) => self
                .parent
                .unwrap()
                .as_call_node()
                .unwrap()
                .opening_loc()
                .is_some(),
            Some(Node::SuperNode { .. }) => self
                .parent
                .unwrap()
                .as_super_node()
                .unwrap()
                .lparen_loc()
                .is_some(),
            Some(Node::YieldNode { .. }) => self
                .parent
                .unwrap()
                .as_yield_node()
                .unwrap()
                .lparen_loc()
                .is_some(),
            _ => false,
        }
    }
}
