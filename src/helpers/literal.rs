use ruby_prism::Node;

/// Mirror rubocop-ast's `Node#recursive_basic_literal?`.
///
/// Composite literals qualify only when every child is itself a basic
/// literal. Operator sends qualify only for rubocop-ast's explicitly allowed
/// recursive literal methods.
pub fn is_recursive_basic_literal(node: &Node) -> bool {
    match node {
        Node::NilNode { .. }
        | Node::TrueNode { .. }
        | Node::FalseNode { .. }
        | Node::IntegerNode { .. }
        | Node::FloatNode { .. }
        | Node::RationalNode { .. }
        | Node::ImaginaryNode { .. }
        | Node::StringNode { .. }
        | Node::SymbolNode { .. }
        | Node::XStringNode { .. }
        | Node::RegularExpressionNode { .. }
        | Node::SourceFileNode { .. }
        | Node::SourceLineNode { .. }
        | Node::SourceEncodingNode { .. } => true,
        Node::InterpolatedStringNode { .. } => node
            .as_interpolated_string_node()
            .unwrap()
            .parts()
            .iter()
            .all(|part| is_recursive_basic_literal(&part)),
        Node::InterpolatedSymbolNode { .. } => node
            .as_interpolated_symbol_node()
            .unwrap()
            .parts()
            .iter()
            .all(|part| is_recursive_basic_literal(&part)),
        Node::InterpolatedXStringNode { .. } => node
            .as_interpolated_x_string_node()
            .unwrap()
            .parts()
            .iter()
            .all(|part| is_recursive_basic_literal(&part)),
        Node::InterpolatedRegularExpressionNode { .. } => node
            .as_interpolated_regular_expression_node()
            .unwrap()
            .parts()
            .iter()
            .all(|part| is_recursive_basic_literal(&part)),
        Node::EmbeddedStatementsNode { .. } => node
            .as_embedded_statements_node()
            .unwrap()
            .statements()
            .map(|statements| {
                statements
                    .body()
                    .iter()
                    .all(|statement| is_recursive_basic_literal(&statement))
            })
            .unwrap_or(true),
        Node::StatementsNode { .. } => node
            .as_statements_node()
            .unwrap()
            .body()
            .iter()
            .all(|statement| is_recursive_basic_literal(&statement)),
        Node::ParenthesesNode { .. } => node
            .as_parentheses_node()
            .unwrap()
            .body()
            .map(|body| is_recursive_basic_literal(&body))
            .unwrap_or(true),
        Node::ArrayNode { .. } => node
            .as_array_node()
            .unwrap()
            .elements()
            .iter()
            .all(|element| is_recursive_basic_literal(&element)),
        Node::HashNode { .. } => node
            .as_hash_node()
            .unwrap()
            .elements()
            .iter()
            .all(|element| {
                element.as_assoc_node().is_some_and(|pair| {
                    is_recursive_basic_literal(&pair.key())
                        && is_recursive_basic_literal(&pair.value())
                })
            }),
        Node::RangeNode { .. } => {
            let range = node.as_range_node().unwrap();
            range.left().as_ref().is_none_or(is_recursive_basic_literal)
                && range
                    .right()
                    .as_ref()
                    .is_none_or(is_recursive_basic_literal)
        }
        Node::AndNode { .. } => {
            let logical = node.as_and_node().unwrap();
            is_recursive_basic_literal(&logical.left())
                && is_recursive_basic_literal(&logical.right())
        }
        Node::OrNode { .. } => {
            let logical = node.as_or_node().unwrap();
            is_recursive_basic_literal(&logical.left())
                && is_recursive_basic_literal(&logical.right())
        }
        Node::CallNode { .. } => {
            let call = node.as_call_node().unwrap();
            let name = call.name().as_slice();
            let allowed = matches!(
                name,
                b"==" | b"===" | b"!=" | b"<=" | b">=" | b">" | b"<" | b"*" | b"!" | b"<=>"
            );
            allowed
                && call
                    .receiver()
                    .as_ref()
                    .is_some_and(is_recursive_basic_literal)
                && call.arguments().is_none_or(|arguments| {
                    arguments
                        .arguments()
                        .iter()
                        .all(|argument| is_recursive_basic_literal(&argument))
                })
        }
        _ => false,
    }
}
