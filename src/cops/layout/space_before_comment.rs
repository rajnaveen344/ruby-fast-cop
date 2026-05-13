//! Layout/SpaceBeforeComment - Checks for space before end-of-line comments.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/layout/space_before_comment.rb

use crate::cops::{CheckContext, Cop};
use crate::offense::{Correction, Location, Offense, Severity};
use ruby_prism::CommentType;

#[derive(Default)]
pub struct SpaceBeforeComment;

impl SpaceBeforeComment {
    pub fn new() -> Self {
        Self
    }
}

impl Cop for SpaceBeforeComment {
    fn name(&self) -> &'static str {
        "Layout/SpaceBeforeComment"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, _node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut offenses = Vec::new();
        let source = ctx.source;
        let bytes = source.as_bytes();
        let parsed = ruby_prism::parse(bytes);

        for comment in parsed.comments() {
            if comment.type_() != CommentType::InlineComment {
                continue;
            }

            let loc = comment.location();
            let start = loc.start_offset();
            let end = loc.end_offset();
            if start == 0 {
                continue;
            }

            let line_start = source[..start].rfind('\n').map_or(0, |idx| idx + 1);
            if source[line_start..start].trim().is_empty() {
                continue;
            }

            if matches!(bytes[start - 1], b' ' | b'\t' | b'\n' | b'\r') {
                continue;
            }

            offenses.push(
                Offense::new(
                    self.name(),
                    "Put a space before an end-of-line comment.",
                    Severity::Convention,
                    Location::from_offsets(source, start, end),
                    ctx.filename,
                )
                .with_correction(Correction::insert(start, " ")),
            );
        }

        offenses
    }
}

crate::register_cop!("Layout/SpaceBeforeComment", |_cfg| {
    Some(Box::new(SpaceBeforeComment::new()))
});
