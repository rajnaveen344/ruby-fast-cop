//! Lint/DuplicateHashKey cop.
//!
//! Ported from https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/lint/duplicate_hash_key.rb

use crate::cops::{CheckContext, Cop};
use crate::helpers::literal::is_recursive_basic_literal;
use crate::offense::{Offense, Severity};
use ruby_prism::Node;

#[derive(Default)]
pub struct DuplicateHashKey;

impl DuplicateHashKey {
    pub fn new() -> Self {
        Self
    }
}

impl Cop for DuplicateHashKey {
    fn name(&self) -> &'static str {
        "Lint/DuplicateHashKey"
    }
    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn check_hash(&self, node: &ruby_prism::HashNode, ctx: &CheckContext) -> Vec<Offense> {
        check_elements_for_duplicates(node.elements().iter().collect::<Vec<_>>(), ctx)
    }

    fn check_keyword_hash(
        &self,
        node: &ruby_prism::KeywordHashNode,
        ctx: &CheckContext,
    ) -> Vec<Offense> {
        check_elements_for_duplicates(node.elements().iter().collect::<Vec<_>>(), ctx)
    }
}

fn check_elements_for_duplicates(elements: Vec<Node>, ctx: &CheckContext) -> Vec<Offense> {
    // For each assoc: derive (comparison_text, offense_start, offense_end).
    // Offense range excludes the trailing `:` for shorthand symbol keys, matching RuboCop.
    let mut keys: Vec<(String, usize, usize)> = Vec::new();
    for el in elements {
        if let Node::AssocNode { .. } = &el {
            let assoc = el.as_assoc_node().unwrap();
            let key = assoc.key();
            if !is_recursive_basic_literal(&key) && !is_constant_ref(&key) {
                continue;
            }
            let is_shorthand_sym = assoc.operator_loc().is_none();
            let (off_start, off_end) = if is_shorthand_sym {
                if let Some(sym) = key.as_symbol_node() {
                    let vloc = sym.value_loc().unwrap_or_else(|| sym.location());
                    (vloc.start_offset(), vloc.end_offset())
                } else {
                    let l = key.location();
                    (l.start_offset(), l.end_offset())
                }
            } else {
                let l = key.location();
                (l.start_offset(), l.end_offset())
            };
            // Comparison text: full key source (consistent across pairs with same style).
            let kl = key.location();
            let cmp = ctx.source[kl.start_offset()..kl.end_offset()].to_string();
            keys.push((cmp, off_start, off_end));
        }
    }

    let mut seen: Vec<String> = Vec::new();
    let mut offenses = Vec::new();
    for (src, off_start, off_end) in &keys {
        if seen.iter().any(|s| s == src) {
            offenses.push(ctx.offense_with_range(
                "Lint/DuplicateHashKey",
                "Duplicated key in hash literal.",
                Severity::Warning,
                *off_start,
                *off_end,
            ));
        } else {
            seen.push(src.clone());
        }
    }
    offenses
}

fn is_constant_ref(node: &Node) -> bool {
    matches!(
        node,
        Node::ConstantReadNode { .. } | Node::ConstantPathNode { .. }
    )
}

crate::register_cop!("Lint/DuplicateHashKey", |_cfg| {
    Some(Box::new(DuplicateHashKey::new()))
});
