//! Naming/RescuedExceptionsVariableName cop
//!
//! Checks that `rescue => var` uses the preferred variable name.
//! Default preferred name: "e".
//!
//! NOTE: Nested rescues are NOT checked (only outer rescue is flagged).
//! Shadow check: if the preferred name is already used as a local variable in the rescue body,
//! skip to avoid shadowing.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/v1.85.0/lib/rubocop/cop/naming/rescued_exceptions_variable_name.rb

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Edit, Offense, Severity};
use ruby_prism::{Node, Visit};

pub struct RescuedExceptionsVariableName {
    preferred_name: String,
}

impl Default for RescuedExceptionsVariableName {
    fn default() -> Self {
        Self {
            preferred_name: "e".to_string(),
        }
    }
}

impl RescuedExceptionsVariableName {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_preferred_name(name: String) -> Self {
        Self {
            preferred_name: name,
        }
    }

    /// Given actual var name and preferred name, compute the expected form.
    /// If actual starts with `_`, preferred should also start with `_`.
    fn expected_name(&self, actual: &str) -> String {
        if actual.starts_with('_') {
            format!("_{}", self.preferred_name)
        } else {
            self.preferred_name.clone()
        }
    }

    fn is_correct(&self, actual: &str) -> bool {
        actual == self.expected_name(actual)
    }
}

/// Returns true if any local variable READ in `node`'s subtree has the given name.
/// Used for shadow check: if preferred name already appears as an lvar, skip.
fn has_lvar_named(node: &Node, name: &str) -> bool {
    struct LvarChecker {
        name: String,
        found: bool,
    }
    impl Visit<'_> for LvarChecker {
        fn visit_local_variable_read_node(&mut self, node: &ruby_prism::LocalVariableReadNode) {
            if String::from_utf8_lossy(node.name().as_slice()) == self.name {
                self.found = true;
            }
        }
        fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode) {
            // Don't check LHS name, but recurse into RHS
            ruby_prism::visit_local_variable_write_node(self, node);
        }
    }
    let mut checker = LvarChecker {
        name: name.to_string(),
        found: false,
    };
    checker.visit(node);
    checker.found
}

/// Build correction edits to rename `old_name` → `new_name` in a rescue body.
/// Rules from RuboCop:
/// - Rename lvar (reads)
/// - For lvasgn/masgn (writes): rename only the RHS, then stop (break)
/// - Handle value omission: `foo:` → insert ` new_name` after `:`
fn build_body_edits(source: &str, body: &Node, old_name: &str, new_name: &str) -> Vec<Edit> {
    struct BodyRenamer {
        old_name: String,
        new_name: String,
        edits: Vec<Edit>,
        stopped: bool,
    }

    impl Visit<'_> for BodyRenamer {
        fn visit_assoc_node(&mut self, node: &ruby_prism::AssocNode) {
            if self.stopped {
                return;
            }
            // Check for value omission: key is symbol, value is ImplicitNode
            let value = node.value();
            if matches!(value, Node::ImplicitNode { .. }) {
                // The key must be a symbol whose name matches old_name
                let key = node.key();
                if let Some(sym) = key.as_symbol_node() {
                    let sym_name = String::from_utf8_lossy(sym.unescaped().as_ref()).to_string();
                    if sym_name == self.old_name {
                        // Insert ` new_name` after the `:` (end of the assoc node's operator)
                        // The operator_loc for `foo:` is the `:` character
                        // We insert after the end of the key symbol (which includes the `:`)
                        let key_end = key.location().end_offset();
                        self.edits.push(Edit {
                            start_offset: key_end,
                            end_offset: key_end,
                            replacement: format!(" {}", self.new_name),
                        });
                        return; // Don't recurse further into this assoc
                    }
                }
            }
            ruby_prism::visit_assoc_node(self, node);
        }

        fn visit_local_variable_read_node(&mut self, node: &ruby_prism::LocalVariableReadNode) {
            if self.stopped {
                return;
            }
            let name = String::from_utf8_lossy(node.name().as_slice()).to_string();
            if name == self.old_name {
                let loc = node.location();
                self.edits.push(Edit {
                    start_offset: loc.start_offset(),
                    end_offset: loc.end_offset(),
                    replacement: self.new_name.clone(),
                });
            }
        }

        fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode) {
            if self.stopped {
                return;
            }
            let name = String::from_utf8_lossy(node.name().as_slice()).to_string();
            if name == self.old_name {
                // Rename only the RHS, then stop further corrections
                let rhs = node.value();
                ruby_prism::visit_local_variable_write_node(self, node);
                self.stopped = true;
                return;
            }
            ruby_prism::visit_local_variable_write_node(self, node);
        }

        fn visit_multi_write_node(&mut self, node: &ruby_prism::MultiWriteNode) {
            if self.stopped {
                return;
            }
            // Check if any LHS target is the old_name
            let has_old_name_lhs = node.lefts().iter().any(|t| {
                if let Some(lv) = t.as_local_variable_target_node() {
                    String::from_utf8_lossy(lv.name().as_slice()) == self.old_name.as_str()
                } else {
                    false
                }
            });
            if has_old_name_lhs {
                // Only rename in the RHS
                if let Some(value) = Some(node.value()) {
                    self.visit(&value);
                }
                self.stopped = true;
                return;
            }
            ruby_prism::visit_multi_write_node(self, node);
        }
    }

    let mut renamer = BodyRenamer {
        old_name: old_name.to_string(),
        new_name: new_name.to_string(),
        edits: Vec::new(),
        stopped: false,
    };
    renamer.visit(body);
    renamer.edits
}

struct RescuedVarVisitor<'a> {
    ctx: &'a CheckContext<'a>,
    cop: &'a RescuedExceptionsVariableName,
    offenses: Vec<Offense>,
    /// True when we are inside the BODY of a rescue (for nested rescue detection)
    inside_rescue_body: bool,
    inside_explicit_begin: bool,
    pending_explicit_rescues: Vec<(usize, String, String)>,
}

impl<'a> RescuedVarVisitor<'a> {
    fn check_rescue(&mut self, node: &ruby_prism::RescueNode) {
        // Skip nested rescues (rescues inside the body of another rescue)
        if self.inside_rescue_body {
            return;
        }

        let reference = match node.reference() {
            Some(r) => r,
            None => return, // No variable binding
        };

        // Only simple local variable (not method calls like `storage.exception`)
        let lv = match reference.as_local_variable_target_node() {
            Some(lv) => lv,
            None => return,
        };

        let actual_name = String::from_utf8_lossy(lv.name().as_slice()).to_string();
        if self.cop.is_correct(&actual_name) {
            return;
        }

        let expected = self.cop.expected_name(&actual_name);

        // Shadow check: if any lvar in the rescue body already uses the preferred name, skip
        if let Some(stmts) = node.statements() {
            let body_node = stmts.as_node();
            if has_lvar_named(&body_node, &expected) {
                return;
            }
        }

        let msg = format!("Use `{}` instead of `{}`.", expected, actual_name);
        let ref_loc = reference.location();

        let offense = self.ctx.offense_with_range(
            "Naming/RescuedExceptionsVariableName",
            &msg,
            Severity::Convention,
            ref_loc.start_offset(),
            ref_loc.end_offset(),
        );

        // Build correction
        let mut edits = vec![Edit {
            start_offset: ref_loc.start_offset(),
            end_offset: ref_loc.end_offset(),
            replacement: expected.clone(),
        }];

        // Rename in rescue body
        if let Some(stmts) = node.statements() {
            let body_node = stmts.as_node();
            let body_edits = build_body_edits(self.ctx.source, &body_node, &actual_name, &expected);
            edits.extend(body_edits);
        }

        // Sort edits descending by offset (for correct application order)
        edits.sort_by(|a, b| b.start_offset.cmp(&a.start_offset));
        edits.dedup_by_key(|e| e.start_offset);

        let correction = Correction { edits };
        self.offenses.push(offense.with_correction(correction));
        if self.inside_explicit_begin {
            self.pending_explicit_rescues
                .push((self.offenses.len() - 1, actual_name, expected));
        }
    }
}

impl<'a> Visit<'a> for RescuedVarVisitor<'a> {
    fn visit_statements_node(&mut self, node: &ruby_prism::StatementsNode<'a>) {
        let children: Vec<Node<'a>> = node.body().iter().collect();
        for (index, child) in children.iter().enumerate() {
            let explicit_begin = child
                .as_begin_node()
                .is_some_and(|begin| begin.begin_keyword_loc().is_some());
            let previous = self.inside_explicit_begin;
            let pending_start = self.pending_explicit_rescues.len();
            self.inside_explicit_begin = explicit_begin;
            self.visit(child);
            self.inside_explicit_begin = previous;

            if explicit_begin {
                let pending: Vec<_> = self.pending_explicit_rescues[pending_start..].to_vec();
                for (offense_index, old_name, new_name) in pending {
                    let Some(correction) = self.offenses[offense_index].correction.as_mut() else {
                        continue;
                    };
                    for sibling in &children[index + 1..] {
                        correction.edits.extend(build_body_edits(
                            self.ctx.source,
                            sibling,
                            &old_name,
                            &new_name,
                        ));
                    }
                    correction
                        .edits
                        .sort_by(|a, b| b.start_offset.cmp(&a.start_offset));
                    correction.edits.dedup_by_key(|edit| edit.start_offset);
                }
            }
        }
    }

    fn visit_rescue_node(&mut self, node: &ruby_prism::RescueNode<'a>) {
        self.check_rescue(node);

        // Visit rescue body with inside_rescue_body = true (to skip nested rescues)
        let prev = self.inside_rescue_body;
        self.inside_rescue_body = true;
        if let Some(stmts) = node.statements() {
            self.visit_statements_node(&stmts);
        }
        self.inside_rescue_body = prev;

        // Visit subsequent rescues (siblings) at the same nesting level
        if let Some(subsequent) = node.subsequent() {
            let n = subsequent.as_node();
            self.visit(&n);
        }
    }
}

impl Cop for RescuedExceptionsVariableName {
    fn name(&self) -> &'static str {
        "Naming/RescuedExceptionsVariableName"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut visitor = RescuedVarVisitor {
            ctx,
            cop: self,
            offenses: Vec::new(),
            inside_rescue_body: false,
            inside_explicit_begin: false,
            pending_explicit_rescues: Vec::new(),
        };
        visitor.visit_program_node(node);
        visitor.offenses
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Cfg {
    preferred_name: String,
}

crate::register_cop!("Naming/RescuedExceptionsVariableName", |cfg| {
    let c: Cfg = cfg.typed("Naming/RescuedExceptionsVariableName");
    let name = if c.preferred_name.is_empty() {
        "e".to_string()
    } else {
        c.preferred_name
    };
    Some(Box::new(
        RescuedExceptionsVariableName::with_preferred_name(name),
    ))
});
