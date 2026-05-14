//! Naming/PredicateMethod - Checks that predicate methods end with `?` and non-predicate
//! methods don't end with `?`.

use crate::cops::{CheckContext, Cop};
use crate::offense::{Offense, Severity};
use regex::Regex;
use ruby_prism::Node;

const MSG_PREDICATE: &str = "Predicate method names should end with `?`.";
const MSG_NON_PREDICATE: &str = "Non-predicate method names should not end with `?`.";
const DEFAULT_ALLOWED_METHODS: &[&str] = &["call"];
const DEFAULT_WAYWARD_PREDICATES: &[&str] = &["infinite?", "nonzero?"];

const OPERATOR_METHODS: &[&str] = &[
    "==", "===", "!=", "<=>", "<", ">", "<=", ">=", "=~", "!~", "&", "|", "^", "~", "<<", ">>",
    "+", "-", "*", "/", "%", "**", "+@", "-@", "[]", "[]=", "`",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Conservative,
    Aggressive,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ReturnKind {
    Boolean,
    NonBoolean,
    UnknownAcceptable,
    Unknown,
}

pub struct PredicateMethod {
    mode: Mode,
    allow_bang_methods: bool,
    allowed_methods: Vec<String>,
    allowed_patterns: Vec<String>,
    wayward_predicates: Vec<String>,
}

impl PredicateMethod {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            allow_bang_methods: false,
            allowed_methods: vec![],
            allowed_patterns: vec![],
            wayward_predicates: vec![],
        }
    }

    pub fn with_config(
        mode: Mode,
        allow_bang_methods: bool,
        allowed_methods: Vec<String>,
        allowed_patterns: Vec<String>,
        wayward_predicates: Vec<String>,
    ) -> Self {
        Self {
            mode,
            allow_bang_methods,
            allowed_methods,
            allowed_patterns,
            wayward_predicates,
        }
    }

    fn is_allowed_method(&self, method_name: &str) -> bool {
        if self.allowed_methods.iter().any(|m| m == method_name) {
            return true;
        }
        self.allowed_patterns
            .iter()
            .any(|pattern| Regex::new(pattern).map_or(false, |re| re.is_match(method_name)))
    }

    /// Classify the last statement of an optional StatementsNode, defaulting to NonBoolean (nil).
    fn classify_stmts_last(
        &self,
        stmts: Option<ruby_prism::StatementsNode>,
        source: &str,
    ) -> ReturnKind {
        stmts
            .and_then(|s| {
                let b: Vec<_> = s.body().iter().collect();
                b.into_iter().last()
            })
            .map_or(ReturnKind::NonBoolean, |last| {
                self.classify_return(&last, source)
            })
    }

    fn classify_return(&self, node: &Node, source: &str) -> ReturnKind {
        match node {
            Node::ReturnNode { .. } => {
                let ret = node.as_return_node().unwrap();
                match ret.arguments() {
                    Some(args) => {
                        let arg_list: Vec<_> = args.arguments().iter().collect();
                        if arg_list.len() == 1 {
                            self.classify_return(&arg_list[0], source)
                        } else {
                            ReturnKind::NonBoolean
                        }
                    }
                    None => ReturnKind::NonBoolean,
                }
            }

            Node::TrueNode { .. } | Node::FalseNode { .. } => ReturnKind::Boolean,

            Node::NilNode { .. }
            | Node::IntegerNode { .. }
            | Node::FloatNode { .. }
            | Node::RationalNode { .. }
            | Node::ImaginaryNode { .. }
            | Node::StringNode { .. }
            | Node::InterpolatedStringNode { .. }
            | Node::SymbolNode { .. }
            | Node::InterpolatedSymbolNode { .. }
            | Node::RegularExpressionNode { .. }
            | Node::InterpolatedRegularExpressionNode { .. }
            | Node::ArrayNode { .. }
            | Node::HashNode { .. }
            | Node::RangeNode { .. }
            | Node::SelfNode { .. }
            | Node::LambdaNode { .. }
            | Node::XStringNode { .. }
            | Node::InterpolatedXStringNode { .. } => ReturnKind::NonBoolean,

            Node::DefinedNode { .. } => ReturnKind::Unknown,

            Node::CallNode { .. } => {
                let call = node.as_call_node().unwrap();
                let name = node_name!(call).to_string();
                if name == "!"
                    || (name == "not" && call.receiver().is_none())
                    || is_comparison_method(&name)
                {
                    return ReturnKind::Boolean;
                }
                if name.ends_with('?') {
                    if self.wayward_predicates.iter().any(|w| w == &name) {
                        return ReturnKind::Unknown;
                    }
                    return ReturnKind::Boolean;
                }
                ReturnKind::UnknownAcceptable
            }

            Node::AndNode { .. } => {
                let n = node.as_and_node().unwrap();
                combine_values(
                    self.classify_return(&n.left(), source),
                    self.classify_return(&n.right(), source),
                    self.mode,
                )
            }
            Node::OrNode { .. } => {
                let n = node.as_or_node().unwrap();
                combine_values(
                    self.classify_return(&n.left(), source),
                    self.classify_return(&n.right(), source),
                    self.mode,
                )
            }

            Node::IfNode { .. } => self.classify_if_chain(node, source),
            Node::UnlessNode { .. } => {
                let n = node.as_unless_node().unwrap();
                let then_kind = self.classify_stmts_last(n.statements(), source);
                let else_kind = n
                    .else_clause()
                    .and_then(|ec| ec.statements())
                    .map_or(ReturnKind::NonBoolean, |stmts| {
                        self.classify_stmts_last(Some(stmts), source)
                    });
                combine_values(then_kind, else_kind, self.mode)
            }

            Node::WhileNode { .. } => {
                self.classify_stmts_last(node.as_while_node().unwrap().statements(), source)
            }
            Node::UntilNode { .. } => {
                self.classify_stmts_last(node.as_until_node().unwrap().statements(), source)
            }

            Node::CaseNode { .. } => self.classify_case_branches(node, source),
            Node::CaseMatchNode { .. } => self.classify_case_match_branches(node, source),

            Node::BeginNode { .. } => {
                ReturnKind::Unknown
            }

            Node::ParenthesesNode { .. } => {
                let paren = node.as_parentheses_node().unwrap();
                paren
                    .body()
                    .map_or(ReturnKind::NonBoolean, |b| self.classify_return(&b, source))
            }

            Node::StatementsNode { .. } => {
                self.classify_stmts_last(Some(node.as_statements_node().unwrap()), source)
            }

            Node::LocalVariableReadNode { .. }
            | Node::InstanceVariableReadNode { .. }
            | Node::ClassVariableReadNode { .. }
            | Node::GlobalVariableReadNode { .. }
            | Node::ConstantReadNode { .. }
            | Node::ConstantPathNode { .. }
            | Node::YieldNode { .. } => ReturnKind::Unknown,

            Node::SuperNode { .. } | Node::ForwardingSuperNode { .. } => {
                ReturnKind::UnknownAcceptable
            }

            _ => ReturnKind::Unknown,
        }
    }

    /// Classify an if/elsif/else chain by walking the subsequent chain.
    fn classify_if_chain(&self, node: &Node, source: &str) -> ReturnKind {
        let if_node = node.as_if_node().unwrap();
        let then_kind = self.classify_stmts_last(if_node.statements(), source);

        let else_kind = match if_node.subsequent() {
            Some(sub) => match &sub {
                Node::ElseNode { .. } => {
                    let ec = sub.as_else_node().unwrap();
                    self.classify_stmts_last(ec.statements(), source)
                }
                Node::IfNode { .. } => self.classify_if_chain(&sub, source),
                _ => self.classify_return(&sub, source),
            },
            None => ReturnKind::NonBoolean,
        };

        combine_values(then_kind, else_kind, self.mode)
    }

    /// Classify case/when branches, folding results.
    fn classify_case_branches(&self, node: &Node, source: &str) -> ReturnKind {
        let case_node = node.as_case_node().unwrap();
        let mut result: Option<ReturnKind> = None;

        for condition in case_node.conditions().iter() {
            if let Node::WhenNode { .. } = &condition {
                let kind = self
                    .classify_stmts_last(condition.as_when_node().unwrap().statements(), source);
                result = Some(result.map_or(kind, |prev| combine_values(prev, kind, self.mode)));
            }
        }

        let else_kind = case_node
            .else_clause()
            .map_or(ReturnKind::NonBoolean, |ec| {
                self.classify_stmts_last(ec.statements(), source)
            });

        result.map_or(else_kind, |prev| combine_values(prev, else_kind, self.mode))
    }

    /// Classify case/in (pattern matching) branches, folding results.
    fn classify_case_match_branches(&self, node: &Node, source: &str) -> ReturnKind {
        let case_match = node.as_case_match_node().unwrap();
        let mut result: Option<ReturnKind> = None;

        for condition in case_match.conditions().iter() {
            if let Node::InNode { .. } = &condition {
                let kind =
                    self.classify_stmts_last(condition.as_in_node().unwrap().statements(), source);
                result = Some(result.map_or(kind, |prev| combine_values(prev, kind, self.mode)));
            }
        }

        let else_kind = case_match
            .else_clause()
            .map_or(ReturnKind::NonBoolean, |ec| {
                self.classify_stmts_last(ec.statements(), source)
            });

        result.map_or(else_kind, |prev| combine_values(prev, else_kind, self.mode))
    }

    fn collect_returns(
        &self,
        body_node: &Node,
        source: &str,
    ) -> (Vec<ReturnKind>, Vec<ReturnKind>) {
        let mut explicit_returns = Vec::new();

        if let Some(stmts) = body_node.as_statements_node() {
            let body: Vec<_> = stmts.body().iter().collect();
            for stmt in &body {
                self.collect_explicit_returns(stmt, source, &mut explicit_returns);
            }
            let implicit = body
                .last()
                .filter(|last| !matches!(last, Node::ReturnNode { .. }))
                .map(|last| self.return_values(last, source, true))
                .unwrap_or_default();
            return (explicit_returns, implicit);
        }

        self.collect_explicit_returns(body_node, source, &mut explicit_returns);
        let implicit = if matches!(body_node, Node::ReturnNode { .. }) {
            Vec::new()
        } else {
            self.return_values(body_node, source, true)
        };
        (explicit_returns, implicit)
    }

    fn return_values(&self, node: &Node, source: &str, unwrap_grouping: bool) -> Vec<ReturnKind> {
        match node {
            Node::ReturnNode { .. } => {
                let ret = node.as_return_node().unwrap();
                match ret.arguments() {
                    Some(args) => {
                        let arg_list: Vec<_> = args.arguments().iter().collect();
                        if arg_list.len() == 1 {
                            self.return_values(&arg_list[0], source, true)
                        } else {
                            vec![ReturnKind::NonBoolean]
                        }
                    }
                    None => vec![ReturnKind::NonBoolean],
                }
            }
            Node::AndNode { .. } => {
                let n = node.as_and_node().unwrap();
                let mut values = self.return_values(&n.left(), source, false);
                values.extend(self.return_values(&n.right(), source, false));
                values
            }
            Node::OrNode { .. } => {
                let n = node.as_or_node().unwrap();
                let mut values = self.return_values(&n.left(), source, false);
                values.extend(self.return_values(&n.right(), source, false));
                values
            }
            Node::IfNode { .. } => self.if_return_values(node, source),
            Node::UnlessNode { .. } => self.unless_return_values(node, source),
            Node::CaseNode { .. } => self.case_return_values(node, source),
            Node::CaseMatchNode { .. } => self.case_match_return_values(node, source),
            Node::WhileNode { .. } => self
                .last_stmt_values(node.as_while_node().unwrap().statements(), source)
                .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            Node::UntilNode { .. } => self
                .last_stmt_values(node.as_until_node().unwrap().statements(), source)
                .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            Node::ParenthesesNode { .. } if unwrap_grouping => {
                let paren = node.as_parentheses_node().unwrap();
                paren
                    .body()
                    .map_or_else(|| vec![ReturnKind::NonBoolean], |body| {
                        self.return_values(&body, source, true)
                    })
            }
            Node::ParenthesesNode { .. } | Node::BeginNode { .. } => vec![ReturnKind::Unknown],
            Node::StatementsNode { .. } => self
                .last_stmt_values(Some(node.as_statements_node().unwrap()), source)
                .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            _ => vec![self.classify_return(node, source)],
        }
    }

    fn last_stmt_values(
        &self,
        stmts: Option<ruby_prism::StatementsNode>,
        source: &str,
    ) -> Option<Vec<ReturnKind>> {
        let stmt = stmts.and_then(|s| {
            let body: Vec<_> = s.body().iter().collect();
            body.into_iter().last()
        })?;
        Some(self.return_values(&stmt, source, true))
    }

    fn if_return_values(&self, node: &Node, source: &str) -> Vec<ReturnKind> {
        let if_node = node.as_if_node().unwrap();
        let mut values = self
            .last_stmt_values(if_node.statements(), source)
            .unwrap_or_else(|| vec![ReturnKind::NonBoolean]);

        if let Some(sub) = if_node.subsequent() {
            match &sub {
                Node::ElseNode { .. } => {
                    values.extend(
                        self.last_stmt_values(sub.as_else_node().unwrap().statements(), source)
                            .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
                    );
                }
                Node::IfNode { .. } => values.extend(self.if_return_values(&sub, source)),
                _ => values.extend(self.return_values(&sub, source, true)),
            }
        } else {
            values.push(ReturnKind::NonBoolean);
        }

        values
    }

    fn unless_return_values(&self, node: &Node, source: &str) -> Vec<ReturnKind> {
        let unless_node = node.as_unless_node().unwrap();
        let mut values = self
            .last_stmt_values(unless_node.statements(), source)
            .unwrap_or_else(|| vec![ReturnKind::NonBoolean]);

        if let Some(else_clause) = unless_node.else_clause() {
            values.extend(
                self.last_stmt_values(else_clause.statements(), source)
                    .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            );
        } else {
            values.push(ReturnKind::NonBoolean);
        }

        values
    }

    fn case_return_values(&self, node: &Node, source: &str) -> Vec<ReturnKind> {
        let case_node = node.as_case_node().unwrap();
        let mut values = Vec::new();

        for condition in case_node.conditions().iter() {
            if let Node::WhenNode { .. } = &condition {
                values.extend(
                    self.last_stmt_values(condition.as_when_node().unwrap().statements(), source)
                        .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
                );
            }
        }

        if let Some(else_clause) = case_node.else_clause() {
            values.extend(
                self.last_stmt_values(else_clause.statements(), source)
                    .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            );
        } else {
            values.push(ReturnKind::NonBoolean);
        }

        values
    }

    fn case_match_return_values(&self, node: &Node, source: &str) -> Vec<ReturnKind> {
        let case_match = node.as_case_match_node().unwrap();
        let mut values = Vec::new();

        for condition in case_match.conditions().iter() {
            if let Node::InNode { .. } = &condition {
                values.extend(
                    self.last_stmt_values(condition.as_in_node().unwrap().statements(), source)
                        .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
                );
            }
        }

        if let Some(else_clause) = case_match.else_clause() {
            values.extend(
                self.last_stmt_values(else_clause.statements(), source)
                    .unwrap_or_else(|| vec![ReturnKind::NonBoolean]),
            );
        } else {
            values.push(ReturnKind::NonBoolean);
        }

        values
    }

    /// Helper: recurse into statements of a node to collect explicit returns.
    fn recurse_stmts(
        &self,
        stmts: Option<ruby_prism::StatementsNode>,
        source: &str,
        returns: &mut Vec<ReturnKind>,
    ) {
        if let Some(s) = stmts {
            for stmt in s.body().iter() {
                self.collect_explicit_returns(&stmt, source, returns);
            }
        }
    }

    fn collect_explicit_returns(&self, node: &Node, source: &str, returns: &mut Vec<ReturnKind>) {
        match node {
            Node::ReturnNode { .. } => {
                returns.extend(self.return_values(node, source, false));
            }
            Node::IfNode { .. } => {
                let if_node = node.as_if_node().unwrap();
                self.recurse_stmts(if_node.statements(), source, returns);
                if let Some(sub) = if_node.subsequent() {
                    self.collect_explicit_returns(&sub, source, returns);
                }
            }
            Node::ElseNode { .. } => {
                self.recurse_stmts(node.as_else_node().unwrap().statements(), source, returns)
            }
            Node::UnlessNode { .. } => {
                let n = node.as_unless_node().unwrap();
                self.recurse_stmts(n.statements(), source, returns);
                if let Some(ec) = n.else_clause() {
                    self.recurse_stmts(ec.statements(), source, returns);
                }
            }
            Node::WhileNode { .. } => {
                self.recurse_stmts(node.as_while_node().unwrap().statements(), source, returns)
            }
            Node::UntilNode { .. } => {
                self.recurse_stmts(node.as_until_node().unwrap().statements(), source, returns)
            }
            Node::CaseNode { .. } => {
                let case_node = node.as_case_node().unwrap();
                for condition in case_node.conditions().iter() {
                    self.collect_explicit_returns(&condition, source, returns);
                }
                if let Some(ec) = case_node.else_clause() {
                    self.recurse_stmts(ec.statements(), source, returns);
                }
            }
            Node::WhenNode { .. } => {
                self.recurse_stmts(node.as_when_node().unwrap().statements(), source, returns)
            }
            Node::BeginNode { .. } => {
                self.recurse_stmts(node.as_begin_node().unwrap().statements(), source, returns)
            }
            Node::RescueNode { .. } => {
                let rescue = node.as_rescue_node().unwrap();
                self.recurse_stmts(rescue.statements(), source, returns);
                for exception in rescue.exceptions().iter() {
                    self.collect_explicit_returns(&exception, source, returns);
                }
                if let Some(subsequent) = rescue.subsequent() {
                    self.recurse_stmts(subsequent.statements(), source, returns);
                }
            }
            Node::StatementsNode { .. } => {
                self.recurse_stmts(Some(node.as_statements_node().unwrap()), source, returns)
            }
            _ => {}
        }
    }

    fn check_method(
        &self,
        method_name: &str,
        name_start_offset: usize,
        name_end_offset: usize,
        body: Option<Node>,
        source: &str,
        ctx: &CheckContext,
    ) -> Vec<Offense> {
        if method_name == "initialize" || OPERATOR_METHODS.contains(&method_name) {
            return vec![];
        }
        if self.is_allowed_method(method_name) {
            return vec![];
        }
        if self.allow_bang_methods && method_name.ends_with('!') {
            return vec![];
        }

        let body_node = match body {
            Some(b) => b,
            None => return vec![],
        };
        if self.is_body_empty(&body_node) {
            return vec![];
        }

        let has_question_mark = method_name.ends_with('?');
        let (explicit_returns, implicit_return) = self.collect_returns(&body_node, source);
        let classification = self.determine_classification(&explicit_returns, &implicit_return);

        let msg = match classification {
            MethodClassification::Predicate if !has_question_mark => MSG_PREDICATE,
            MethodClassification::NonPredicate if has_question_mark => MSG_NON_PREDICATE,
            _ => return vec![],
        };

        vec![ctx.offense_with_range(
            self.name(),
            msg,
            self.severity(),
            name_start_offset,
            name_end_offset,
        )]
    }

    fn is_body_empty(&self, body: &Node) -> bool {
        if let Some(stmts) = body.as_statements_node() {
            let body_stmts: Vec<_> = stmts.body().iter().collect();
            return body_stmts.is_empty()
                || (body_stmts.len() == 1 && self.is_empty_parens_tree(&body_stmts[0]));
        }
        false
    }

    fn is_empty_parens_tree(&self, node: &Node) -> bool {
        match node {
            Node::ParenthesesNode { .. } => node.as_parentheses_node().unwrap().body().is_none(),
            Node::CaseMatchNode { .. } => {
                let case_match = node.as_case_match_node().unwrap();
                case_match.conditions().iter().all(|condition| {
                    if let Node::InNode { .. } = &condition {
                        let in_node = condition.as_in_node().unwrap();
                        in_node.statements().map_or(false, |stmts| {
                            let body: Vec<_> = stmts.body().iter().collect();
                            body.len() == 1 && self.is_empty_parens_tree(&body[0])
                        })
                    } else {
                        false
                    }
                })
            }
            _ => false,
        }
    }

    fn determine_classification(
        &self,
        explicit_returns: &[ReturnKind],
        implicit_return: &[ReturnKind],
    ) -> MethodClassification {
        let mut all_returns: Vec<ReturnKind> = explicit_returns.to_vec();
        all_returns.extend_from_slice(implicit_return);
        if all_returns.is_empty() {
            return MethodClassification::Acceptable;
        }

        let any_boolean = all_returns.iter().any(|k| *k == ReturnKind::Boolean);
        let any_non_boolean = all_returns.iter().any(|k| *k == ReturnKind::NonBoolean);
        let any_conservative_acceptable = all_returns
            .iter()
            .any(|k| *k == ReturnKind::UnknownAcceptable);
        let all_boolean = all_returns.iter().all(|k| *k == ReturnKind::Boolean);
        if all_boolean {
            return MethodClassification::Predicate;
        }

        match self.mode {
            Mode::Conservative => {
                if any_conservative_acceptable {
                    return MethodClassification::Acceptable;
                }
                if any_non_boolean && !any_boolean {
                    MethodClassification::NonPredicate
                } else {
                    MethodClassification::Acceptable
                }
            }
            Mode::Aggressive => {
                if all_returns.iter().any(|k| *k == ReturnKind::NonBoolean) {
                    MethodClassification::NonPredicate
                } else {
                    MethodClassification::Acceptable
                }
            }
        }
    }
}

fn is_comparison_method(name: &str) -> bool {
    matches!(
        name,
        "==" | "===" | "!=" | "<" | ">" | "<=" | ">=" | "=~" | "!~" | "match?"
    )
}

fn combine_values(a: ReturnKind, b: ReturnKind, mode: Mode) -> ReturnKind {
    match (a, b) {
        (ReturnKind::Boolean, ReturnKind::Boolean) => ReturnKind::Boolean,
        (ReturnKind::NonBoolean, ReturnKind::NonBoolean) => ReturnKind::NonBoolean,
        _ if mode == Mode::Aggressive
            && (a == ReturnKind::NonBoolean || b == ReturnKind::NonBoolean) =>
        {
            ReturnKind::NonBoolean
        }
        (ReturnKind::UnknownAcceptable, _) | (_, ReturnKind::UnknownAcceptable)
            if mode == Mode::Conservative =>
        {
            ReturnKind::UnknownAcceptable
        }
        (ReturnKind::NonBoolean, ReturnKind::Unknown)
        | (ReturnKind::Unknown, ReturnKind::NonBoolean) => ReturnKind::NonBoolean,
        _ => ReturnKind::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum MethodClassification {
    Predicate,
    NonPredicate,
    Acceptable,
}

impl Cop for PredicateMethod {
    fn name(&self) -> &'static str {
        "Naming/PredicateMethod"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_def(&self, node: &ruby_prism::DefNode, ctx: &CheckContext) -> Vec<Offense> {
        let method_name = node_name!(node).to_string();
        let name_loc = node.name_loc();
        self.check_method(
            &method_name,
            name_loc.start_offset(),
            name_loc.end_offset(),
            node.body(),
            ctx.source,
            ctx,
        )
    }
}

crate::register_cop!("Naming/PredicateMethod", |cfg| {
    let cop_config = cfg.get_cop_config("Naming/PredicateMethod");
    let mode = cop_config
        .and_then(|c| c.raw.get("Mode"))
        .and_then(|v| v.as_str())
        .map(|s| match s {
            "aggressive" => Mode::Aggressive,
            _ => Mode::Conservative,
        })
        .unwrap_or(Mode::Conservative);
    let allow_bang = cop_config
        .and_then(|c| c.raw.get("AllowBangMethods"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let allowed_methods = cop_config
        .and_then(|c| c.raw.get("AllowedMethods"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| {
            DEFAULT_ALLOWED_METHODS
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        });
    let allowed_patterns = cop_config
        .and_then(|c| c.raw.get("AllowedPatterns"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| Vec::new());
    let wayward_predicates = cop_config
        .and_then(|c| c.raw.get("WaywardPredicates"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| {
            DEFAULT_WAYWARD_PREDICATES
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        });
    Some(Box::new(PredicateMethod::with_config(
        mode,
        allow_bang,
        allowed_methods,
        allowed_patterns,
        wayward_predicates,
    )))
});
