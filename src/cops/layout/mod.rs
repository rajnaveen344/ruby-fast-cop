#[cfg(fuzzing)]
include!(concat!(env!("OUT_DIR"), "/fuzz_registry_layout.rs"));

mod access_modifier_indentation;
mod class_structure;
pub use class_structure::ClassStructure;
mod argument_alignment;
mod array_alignment;
mod assignment_indentation;
mod begin_end_alignment;
mod block_alignment;
mod block_end_newline;
mod case_indentation;
mod closing_heredoc_indentation;
mod closing_parenthesis_indentation;
mod comment_indentation;
mod condition_position;
mod def_end_alignment;
mod dot_position;
mod else_alignment;
mod empty_comment;
mod empty_line_after_guard_clause;
mod empty_line_after_magic_comment;
mod empty_line_after_multiline_condition;
mod empty_line_between_defs;
mod empty_lines;
mod empty_lines_after_module_inclusion;
mod empty_lines_around_access_modifier;
mod empty_lines_around_arguments;
mod empty_lines_around_attribute_accessor;
mod empty_lines_around_begin_body;
mod empty_lines_around_block_body;
mod empty_lines_around_class_body;
mod empty_lines_around_exception_handling_keywords;
mod empty_lines_around_method_body;
mod empty_lines_around_module_body;
mod end_alignment;
mod end_of_line;
mod extra_spacing;
mod first_argument_indentation;
mod first_array_element_indentation;
mod first_array_element_line_break;
mod first_hash_element_indentation;
mod first_hash_element_line_break;
mod first_method_argument_line_break;
mod first_method_parameter_line_break;
mod first_parameter_indentation;
mod hash_alignment;
mod heredoc_argument_closing_parenthesis;
mod heredoc_indentation;
mod indentation_consistency;
mod indentation_style;
mod indentation_width;
mod initial_indentation;
mod leading_comment_space;
mod leading_empty_lines;
mod line_continuation_leading_space;
mod line_continuation_spacing;
mod line_end_string_concatenation_indentation;
mod line_length;
mod multiline_array_brace_layout;
mod multiline_array_line_breaks;
mod multiline_assignment_layout;
mod multiline_block_layout;
mod multiline_hash_brace_layout;
mod multiline_hash_key_line_breaks;
mod multiline_method_argument_line_breaks;
mod multiline_method_call_brace_layout;
mod multiline_method_call_indentation;
mod multiline_method_definition_brace_layout;
mod multiline_method_parameter_line_breaks;
mod multiline_operation_indentation;
mod parameter_alignment;
mod redundant_line_break;
mod rescue_ensure_alignment;
mod single_line_block_chain;
mod space_after_colon;
mod space_after_comma;
mod space_after_method_name;
mod space_after_not;
mod space_after_semicolon;
mod space_around_block_parameters;
mod space_around_equals_in_parameter_default;
mod space_around_keyword;
mod space_around_method_call_operator;
mod space_around_operators;
mod space_before_block_braces;
mod space_before_brackets;
mod space_before_comma;
mod space_before_comment;
mod space_before_first_arg;
mod space_before_semicolon;
mod space_in_lambda_literal;
mod space_inside_array_literal_brackets;
mod space_inside_array_percent_literal;
mod space_inside_block_braces;
mod space_inside_hash_literal_braces;
mod space_inside_parens;
mod space_inside_percent_literal_delimiters;
mod space_inside_range_literal;
mod space_inside_reference_brackets;
mod space_inside_string_interpolation;
mod trailing_empty_lines;
mod trailing_whitespace;

pub use crate::helpers::multiline_literal_brace_layout::BraceLayoutStyle as MultilineBraceLayoutStyle;
pub use access_modifier_indentation::{AccessModifierIndentation, AccessModifierIndentationStyle};
pub use assignment_indentation::AssignmentIndentation;
pub use begin_end_alignment::{BeginEndAlignment, BeginEndAlignmentStyle};
pub use block_alignment::{BlockAlignment, BlockAlignmentStyle};
pub use block_end_newline::BlockEndNewline;
pub use case_indentation::CaseIndentation;
pub use closing_heredoc_indentation::ClosingHeredocIndentation;
pub use closing_parenthesis_indentation::ClosingParenthesisIndentation;
pub use comment_indentation::CommentIndentation;
pub use condition_position::ConditionPosition;
pub use def_end_alignment::{DefEndAlignment, DefEndAlignmentStyle};
pub use dot_position::{DotPosition, DotStyle};
pub use else_alignment::ElseAlignment;
pub use empty_comment::EmptyComment;
pub use empty_line_after_guard_clause::EmptyLineAfterGuardClause;
pub use empty_line_after_magic_comment::EmptyLineAfterMagicComment;
pub use empty_line_after_multiline_condition::EmptyLineAfterMultilineCondition;
pub use empty_line_between_defs::EmptyLineBetweenDefs;
pub use empty_lines::EmptyLines;
pub use empty_lines_after_module_inclusion::EmptyLinesAfterModuleInclusion;
pub use empty_lines_around_access_modifier::{
    EmptyLinesAroundAccessModifier, EnforcedStyle as EmptyLinesAroundAccessModifierStyle,
};
pub use empty_lines_around_arguments::EmptyLinesAroundArguments;
pub use empty_lines_around_attribute_accessor::EmptyLinesAroundAttributeAccessor;
pub use empty_lines_around_begin_body::EmptyLinesAroundBeginBody;
pub use empty_lines_around_block_body::{
    EmptyLinesAroundBlockBody, EmptyLinesAroundBlockBodyStyle,
};
pub use empty_lines_around_class_body::{
    EmptyLinesAroundClassBody, EmptyLinesAroundClassBodyStyle,
};
pub use empty_lines_around_exception_handling_keywords::EmptyLinesAroundExceptionHandlingKeywords;
pub use empty_lines_around_method_body::EmptyLinesAroundMethodBody;
pub use empty_lines_around_module_body::{
    EmptyLinesAroundModuleBody, EmptyLinesAroundModuleBodyStyle,
};
pub use end_alignment::{EndAlignment, EndAlignmentStyle};
pub use end_of_line::{EndOfLine, EolStyle};
pub use extra_spacing::ExtraSpacing;
pub use first_argument_indentation::{FirstArgumentIndentation, FirstArgumentIndentationStyle};
pub use first_array_element_indentation::{
    FirstArrayElementIndentation, Style as FirstArrayElementIndentationStyle,
};
pub use first_array_element_line_break::FirstArrayElementLineBreak;
pub use first_hash_element_indentation::{
    FirstHashElementIndentation, Style as FirstHashElementIndentationStyle,
};
pub use first_hash_element_line_break::FirstHashElementLineBreak;
pub use first_method_argument_line_break::FirstMethodArgumentLineBreak;
pub use first_method_parameter_line_break::FirstMethodParameterLineBreak;
pub use first_parameter_indentation::{FirstParamStyle, FirstParameterIndentation};
pub use hash_alignment::{
    AlignmentStyle as HashAlignmentStyle, HashAlignment,
    LastArgumentHashStyle as HashAlignmentLastArgStyle,
};
pub use heredoc_argument_closing_parenthesis::HeredocArgumentClosingParenthesis;
pub use heredoc_indentation::HeredocIndentation;
pub use indentation_consistency::{IndentationConsistency, IndentationConsistencyStyle};
pub use indentation_style::{IndentationStyle, IndentationStyleMode};
pub use indentation_width::{
    AccessModifierStyle as IndentationWidthAccessModifierStyle,
    AlignWithStyle as IndentationWidthAlignWithStyle,
    ConsistencyStyle as IndentationWidthConsistencyStyle,
    DefEndAlignStyle as IndentationWidthDefEndAlignStyle,
    EndAlignStyle as IndentationWidthEndAlignStyle, IndentStyle as IndentationWidthIndentStyle,
    IndentationWidth,
};
pub use initial_indentation::InitialIndentation;
pub use leading_comment_space::LeadingCommentSpace;
pub use leading_empty_lines::LeadingEmptyLines;
pub use line_continuation_leading_space::{
    LineContinuationLeadingSpace, LineContinuationLeadingSpaceStyle,
};
pub use line_continuation_spacing::{LineContinuationSpacing, LineContinuationSpacingStyle};
pub use line_end_string_concatenation_indentation::{
    LineEndStringConcatenationIndentation, LineEndStringConcatenationIndentationStyle,
};
pub use line_length::{AllowHeredoc, LineLength};
pub use multiline_array_brace_layout::MultilineArrayBraceLayout;
pub use multiline_array_line_breaks::MultilineArrayLineBreaks;
pub use multiline_assignment_layout::MultilineAssignmentLayout;
pub use multiline_block_layout::MultilineBlockLayout;
pub use multiline_hash_brace_layout::MultilineHashBraceLayout;
pub use multiline_hash_key_line_breaks::MultilineHashKeyLineBreaks;
pub use multiline_method_argument_line_breaks::MultilineMethodArgumentLineBreaks;
pub use multiline_method_call_brace_layout::MultilineMethodCallBraceLayout;
pub use multiline_method_call_indentation::{
    MultilineMethodCallIndentation, Style as MultilineMethodCallIndentationStyle,
};
pub use multiline_method_definition_brace_layout::MultilineMethodDefinitionBraceLayout;
pub use multiline_method_parameter_line_breaks::MultilineMethodParameterLineBreaks;
pub use multiline_operation_indentation::{
    MultilineOperationIndentation, Style as MultilineOperationIndentationStyle,
};
pub use redundant_line_break::RedundantLineBreak;
pub use rescue_ensure_alignment::RescueEnsureAlignment;
pub use single_line_block_chain::SingleLineBlockChain;
pub use space_after_colon::SpaceAfterColon;
pub use space_after_comma::SpaceAfterComma;
pub use space_after_method_name::SpaceAfterMethodName;
pub use space_after_not::SpaceAfterNot;
pub use space_after_semicolon::SpaceAfterSemicolon;
pub use space_around_block_parameters::{
    SpaceAroundBlockParameters, Style as SpaceAroundBlockParametersStyle,
};
pub use space_around_equals_in_parameter_default::{
    SpaceAroundEqualsInParameterDefault, SpaceAroundEqualsStyle,
};
pub use space_around_keyword::SpaceAroundKeyword;
pub use space_around_method_call_operator::SpaceAroundMethodCallOperator;
pub use space_around_operators::SpaceAroundOperators;
pub use space_before_block_braces::{BlockBraceStyle, SpaceBeforeBlockBraces};
pub use space_before_brackets::SpaceBeforeBrackets;
pub use space_before_comma::SpaceBeforeComma;
pub use space_before_comment::SpaceBeforeComment;
pub use space_before_first_arg::SpaceBeforeFirstArg;
pub use space_before_semicolon::SpaceBeforeSemicolon;
pub use space_in_lambda_literal::{LambdaSpaceStyle, SpaceInLambdaLiteral};
pub use space_inside_array_literal_brackets::{
    EmptyBracketsStyle as SpaceInsideArrayLiteralBracketsEmptyStyle,
    SpaceInsideArrayLiteralBrackets, SpaceInsideArrayLiteralBracketsStyle,
};
pub use space_inside_array_percent_literal::SpaceInsideArrayPercentLiteral;
pub use space_inside_block_braces::{
    BlockEmptyBracesStyle as SpaceInsideBlockBracesEmptyStyle, SpaceInsideBlockBraces,
    SpaceInsideBlockBracesStyle,
};
pub use space_inside_hash_literal_braces::{
    HashEmptyBracesStyle as SpaceInsideHashLiteralBracesEmptyStyle, SpaceInsideHashLiteralBraces,
    SpaceInsideHashLiteralBracesStyle,
};
pub use space_inside_parens::{SpaceInsideParens, SpaceInsideParensStyle};
pub use space_inside_percent_literal_delimiters::SpaceInsidePercentLiteralDelimiters;
pub use space_inside_range_literal::SpaceInsideRangeLiteral;
pub use space_inside_reference_brackets::{
    ReferenceEmptyBracketsStyle as SpaceInsideReferenceBracketsEmptyStyle,
    SpaceInsideReferenceBrackets, SpaceInsideReferenceBracketsStyle,
};
pub use space_inside_string_interpolation::{
    EnforcedStyle as SpaceInsideStringInterpolationStyle, SpaceInsideStringInterpolation,
};
pub use trailing_empty_lines::{EnforcedStyle as TrailingEmptyLinesStyle, TrailingEmptyLines};
pub use trailing_whitespace::TrailingWhitespace;
