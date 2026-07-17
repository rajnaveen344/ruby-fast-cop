//! Lint/UselessRuby2Keywords cop.
//! https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/lint/useless_ruby2_keywords.rb

use crate::cops::{CheckContext, Cop};
use crate::offense::{Offense, Severity};
use ruby_prism::{CallNode, Visit};

#[derive(Default)]
pub struct UselessRuby2Keywords;

impl UselessRuby2Keywords {
    pub fn new() -> Self {
        Self
    }
}

impl Cop for UselessRuby2Keywords {
    fn name(&self) -> &'static str {
        "Lint/UselessRuby2Keywords"
    }
    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn check_program(&self, node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut visitor = StackedVisitor {
            ctx,
            offenses: Vec::new(),
            definitions: Vec::new(),
        };
        visitor.visit_program_node(node);
        visitor.offenses
    }
}

fn parameters_allowed(p: &ruby_prism::ParametersNode) -> bool {
    p.rest().is_some() && p.keywords().is_empty() && p.keyword_rest().is_none()
}

fn def_arguments_allowed(def: &ruby_prism::DefNode) -> bool {
    match def.parameters() {
        Some(p) => parameters_allowed(&p),
        None => false,
    }
}

fn block_arguments_allowed(block: &ruby_prism::BlockNode) -> bool {
    let params = match block.parameters() {
        Some(p) => p,
        None => return false,
    };
    if let Some(bp) = params.as_block_parameters_node() {
        match bp.parameters() {
            Some(inner) => parameters_allowed(&inner),
            None => false,
        }
    } else {
        // numbered or it block → not allowed
        false
    }
}

fn dynamic_method_definition(call: &CallNode<'_>) -> Option<MethodDefinition> {
    if call.name().as_slice() != b"define_method" {
        return None;
    }
    let args = call.arguments()?;
    let first = args.arguments().iter().next()?;
    let sym = first.as_symbol_node()?;
    let val = sym.unescaped();
    let name = String::from_utf8_lossy(val).into_owned();
    let block = call.block()?;
    let block = block.as_block_node()?;
    Some(MethodDefinition {
        name,
        allowed: block_arguments_allowed(&block),
    })
}

struct MethodDefinition {
    name: String,
    allowed: bool,
}

fn direct_method_definitions(statements: &ruby_prism::StatementsNode<'_>) -> Vec<MethodDefinition> {
    let mut definitions = Vec::new();
    for node in statements.body().iter() {
        if let Some(def) = node.as_def_node() {
            definitions.push(MethodDefinition {
                name: String::from_utf8_lossy(def.name().as_slice()).into_owned(),
                allowed: def_arguments_allowed(&def),
            });
        } else if let Some(call) = node.as_call_node() {
            if let Some(definition) = dynamic_method_definition(&call) {
                definitions.push(definition);
            }
        }
    }
    definitions
}

struct StackedVisitor<'a> {
    ctx: &'a CheckContext<'a>,
    offenses: Vec<Offense>,
    definitions: Vec<Vec<MethodDefinition>>,
}

impl StackedVisitor<'_> {
    fn find_method(&self, method_name: &str) -> Option<&MethodDefinition> {
        self.definitions
            .iter()
            .rev()
            .flat_map(|definitions| definitions.iter())
            .find(|definition| definition.name == method_name)
    }

    fn check_call(&mut self, call: &CallNode<'_>) {
        if call.receiver().is_some() {
            return;
        }
        if call.name().as_slice() != b"ruby2_keywords" {
            return;
        }
        let args = match call.arguments() {
            Some(a) => a,
            None => return,
        };
        let first = match args.arguments().iter().next() {
            Some(a) => a,
            None => return,
        };

        if let Some(def) = first.as_def_node() {
            if def_arguments_allowed(&def) {
                return;
            }
            if let Some(s) = call.message_loc() {
                let method_name = String::from_utf8_lossy(def.name().as_slice());
                self.offenses.push(self.ctx.offense_with_range(
                    "Lint/UselessRuby2Keywords",
                    &format!(
                        "`ruby2_keywords` is unnecessary for method `{}`.",
                        method_name
                    ),
                    Severity::Warning,
                    s.start_offset(),
                    s.end_offset(),
                ));
            }
        } else if let Some(sym) = first.as_symbol_node() {
            let method_name_bytes = sym.unescaped();
            let method_name = String::from_utf8_lossy(method_name_bytes).into_owned();
            let allowed = match self.find_method(&method_name) {
                Some(definition) => definition.allowed,
                None => return,
            };
            if allowed {
                return;
            }
            let loc = call.location();
            self.offenses.push(self.ctx.offense_with_range(
                "Lint/UselessRuby2Keywords",
                &format!(
                    "`ruby2_keywords` is unnecessary for method `{}`.",
                    method_name
                ),
                Severity::Warning,
                loc.start_offset(),
                loc.end_offset(),
            ));
        }
    }
}

impl<'pr> Visit<'pr> for StackedVisitor<'_> {
    fn visit_statements_node(&mut self, node: &ruby_prism::StatementsNode<'pr>) {
        self.definitions.push(direct_method_definitions(node));
        ruby_prism::visit_statements_node(self, node);
        self.definitions.pop();
    }

    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        self.check_call(node);
        ruby_prism::visit_call_node(self, node);
    }
}

crate::register_cop!("Lint/UselessRuby2Keywords", |_cfg| {
    Some(Box::new(UselessRuby2Keywords::new()))
});
