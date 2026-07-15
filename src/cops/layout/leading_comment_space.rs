//! Layout/LeadingCommentSpace - Checks whether comments have a leading space after the #.
//!
//! Ported from: https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/layout/leading_comment_space.rb

use crate::cops::{CheckContext, Cop};
use crate::helpers::source::{col_at_offset, line_at_offset, line_start_offset};
use crate::offense::{Correction, Location, Offense, Severity};

pub struct LeadingCommentSpace {
    allow_doxygen_comment_style: bool,
    allow_gemfile_ruby_comment: bool,
    allow_rbs_inline_annotation: bool,
    allow_steep_annotation: bool,
}

impl LeadingCommentSpace {
    pub fn new() -> Self {
        Self {
            allow_doxygen_comment_style: false,
            allow_gemfile_ruby_comment: false,
            allow_rbs_inline_annotation: false,
            allow_steep_annotation: false,
        }
    }

    pub fn with_config(
        allow_doxygen_comment_style: bool,
        allow_gemfile_ruby_comment: bool,
        allow_rbs_inline_annotation: bool,
        allow_steep_annotation: bool,
    ) -> Self {
        Self {
            allow_doxygen_comment_style,
            allow_gemfile_ruby_comment,
            allow_rbs_inline_annotation,
            allow_steep_annotation,
        }
    }

    /// Check if a comment is exempt from the leading space rule.
    fn is_exempt_comment(
        &self,
        comment_text: &str,
        line_index: usize,
        is_first_on_line: bool,
        filename: &str,
    ) -> bool {
        let after_hash = &comment_text[1..]; // Everything after the #

        // Empty comment: just "#"
        if after_hash.is_empty() {
            return true;
        }

        // Already has a space
        if after_hash.starts_with(' ') || after_hash.starts_with('\t') {
            return true;
        }

        // Multiple # (e.g., "####", "######")
        if after_hash.starts_with('#') {
            return true;
        }

        // Decorative ruler comments such as `#-----` are accepted by RuboCop's
        // token path as border-style comments rather than prose comments.
        if after_hash.len() >= 2 && after_hash.chars().all(|c| c == '-' || c == '=') {
            return true;
        }

        // Sprockets directive: #=
        if after_hash.starts_with('=') {
            return true;
        }

        // RDoc toggle comments: #++ and #--
        if after_hash == "++" || after_hash == "--" {
            return true;
        }

        // Shebang on first line: #!/... or #! ... (multiline shebangs)
        if line_index == 0 && after_hash.starts_with('!') {
            return true;
        }

        // Multiline shebang continuation: #! on lines after a line-0 shebang
        // (handled by checking if line_index > 0 && starts with #!)
        // Actually, shebangs on first line exempt ALL #! lines that follow
        // But we need to know if line 0 was a shebang. We handle this in the caller.

        // Doxygen comments: #* or #**
        if self.allow_doxygen_comment_style && after_hash.starts_with('*') {
            return true;
        }

        // RBS inline annotations: #:, #|, #[
        if self.allow_rbs_inline_annotation
            && (after_hash.starts_with(':')
                || after_hash.starts_with('|')
                || after_hash.starts_with('['))
        {
            return true;
        }

        // Steep annotations: #$ or #: (Steep uses #: for type annotations)
        if self.allow_steep_annotation
            && (after_hash.starts_with('$') || after_hash.starts_with(':'))
        {
            return true;
        }

        // Gemfile ruby comment: #ruby= or #ruby-
        // Only allowed in files named "Gemfile"
        if self.allow_gemfile_ruby_comment
            && is_first_on_line
            && (after_hash.starts_with("ruby=") || after_hash.starts_with("ruby-"))
        {
            let fname = std::path::Path::new(filename)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("");
            if fname == "Gemfile" {
                return true;
            }
        }

        false
    }
}

impl Cop for LeadingCommentSpace {
    fn name(&self) -> &'static str {
        "Layout/LeadingCommentSpace"
    }

    fn severity(&self) -> Severity {
        Severity::Convention
    }

    fn check_program(&self, _node: &ruby_prism::ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
        let mut offenses = Vec::new();
        let mut first_line_is_shebang = false;

        let parsed = ruby_prism::parse(ctx.source.as_bytes());
        for comment in parsed.comments() {
            let loc = comment.location();
            let start = loc.start_offset();
            let end = loc.end_offset();
            let comment_text = &ctx.source[start..end];
            if !comment_text.starts_with('#') || comment_text.len() <= 1 {
                continue;
            }

            let line_num = line_at_offset(ctx.source, start);
            let line_index = (line_num - 1) as usize;
            let line_start = line_start_offset(ctx.source, start);
            let is_first_on_line = ctx.source[line_start..start].trim().is_empty();
            let after_hash = &comment_text[1..];

            if line_index == 0 && comment_text.starts_with("#!") {
                first_line_is_shebang = true;
                continue;
            }

            if first_line_is_shebang && line_index > 0 && comment_text.starts_with("#!") {
                continue;
            }

            if self.is_exempt_comment(comment_text, line_index, is_first_on_line, ctx.filename) {
                continue;
            }

            if line_index == 0
                && after_hash.starts_with('\\')
                && ctx.filename.ends_with("config.ru")
            {
                continue;
            }

            let char_start = col_at_offset(ctx.source, start);
            let comment_char_len = comment_text.chars().count() as u32;
            let correction = Correction::insert(start + 1, " ");

            offenses.push(
                Offense::new(
                    self.name(),
                    "Missing space after `#`.",
                    self.severity(),
                    Location::new(
                        line_num,
                        char_start,
                        line_num,
                        char_start + comment_char_len,
                    ),
                    ctx.filename,
                )
                .with_correction(correction),
            );
        }

        offenses
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct Cfg {
    allow_doxygen_comment_style: bool,
    allow_gemfile_ruby_comment: bool,
    #[serde(rename = "AllowRBSInlineAnnotation")]
    allow_rbs_inline_annotation: bool,
    allow_steep_annotation: bool,
}

crate::register_cop!("Layout/LeadingCommentSpace", |cfg| {
    let c: Cfg = cfg.typed("Layout/LeadingCommentSpace");
    Some(Box::new(LeadingCommentSpace::with_config(
        c.allow_doxygen_comment_style,
        c.allow_gemfile_ruby_comment,
        c.allow_rbs_inline_annotation,
        c.allow_steep_annotation,
    )))
});
