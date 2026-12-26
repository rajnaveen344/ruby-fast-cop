mod accessor_method_name;
#[cfg(fuzzing)]
include!(concat!(env!("OUT_DIR"), "/fuzz_registry_naming.rs"));

mod ascii_identifiers;
mod binary_operator_parameter_name;
mod block_parameter_name;
mod class_and_module_camel_case;
mod constant_name;
mod file_name;
mod heredoc_delimiter_case;
mod heredoc_delimiter_naming;
mod memoized_instance_variable_name;
mod method_name;
mod method_parameter_name;
mod predicate_method;
mod predicate_prefix;
mod rescued_exceptions_variable_name;
mod variable_name;
mod variable_number;

pub use accessor_method_name::AccessorMethodName;
pub use ascii_identifiers::AsciiIdentifiers;
pub use binary_operator_parameter_name::BinaryOperatorParameterName;
pub use block_parameter_name::BlockParameterName;
pub use class_and_module_camel_case::ClassAndModuleCamelCase;
pub use constant_name::ConstantName;
pub use file_name::FileName;
pub use heredoc_delimiter_case::HeredocDelimiterCase;
pub use heredoc_delimiter_naming::HeredocDelimiterNaming;
pub use memoized_instance_variable_name::{LeadingUnderscoreStyle, MemoizedInstanceVariableName};
pub use method_name::{MethodName, MethodNameStyle};
pub use method_parameter_name::MethodParameterName;
pub use predicate_method::{Mode as PredicateMethodMode, PredicateMethod};
pub use predicate_prefix::PredicatePrefix;
pub use rescued_exceptions_variable_name::RescuedExceptionsVariableName;
pub use variable_name::{VariableName, VariableNameStyle};
pub use variable_number::{VariableNumber, VariableNumberStyle};

mod block_forwarding;
pub use block_forwarding::{BlockForwarding, BlockForwardingStyle};
mod inclusive_language;
pub use inclusive_language::InclusiveLanguage;
