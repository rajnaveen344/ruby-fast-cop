//! Source edits for removing surrounding parentheses.
//!
//! Cops decide whether parens are redundant. This helper only performs the
//! source surgery, including heredoc and comma edge cases.

use crate::helpers::parentheses;
use crate::offense::{Correction, Edit};
use ruby_prism::Node;

pub fn remove_surrounding_parens(
    source: &str,
    body: &Node,
    open: usize,
    close: usize,
) -> Correction {
    let (inner_start, inner_end) = parentheses::inner_offsets(body);
    let inner_text = &source[inner_start..inner_end];
    let src_bytes = source.as_bytes();
    let is_heredoc =
        inner_start + 2 <= source.len() && &source[inner_start..inner_start + 2] == "<<";

    if is_heredoc {
        return remove_heredoc_parens(source, src_bytes, open, close, inner_start, inner_end);
    }

    let replacement = if close < source.len() && src_bytes[close] == b'?' {
        format!("{} ", inner_text)
    } else {
        inner_text.to_string()
    };
    Correction::replace(open, close, &replacement)
}

fn remove_heredoc_parens(
    source: &str,
    src_bytes: &[u8],
    open: usize,
    close: usize,
    inner_start: usize,
    inner_end: usize,
) -> Correction {
    let mut edits = vec![Edit {
        start_offset: open,
        end_offset: inner_start,
        replacement: String::new(),
    }];

    let mut term_end = close - 1;
    while term_end > inner_end && src_bytes[term_end - 1] != b'\n' {
        term_end -= 1;
    }

    let mut line_end = close;
    while line_end < src_bytes.len() && src_bytes[line_end] != b'\n' {
        line_end += 1;
    }
    if line_end < src_bytes.len() {
        line_end += 1;
    }
    let trailing = &source[close..line_end];

    if trailing.contains(',') {
        edits.push(Edit {
            start_offset: inner_end,
            end_offset: inner_end,
            replacement: ",".to_string(),
        });
        edits.push(Edit {
            start_offset: term_end,
            end_offset: line_end,
            replacement: String::new(),
        });
    } else {
        let mut paren_end = close;
        if paren_end < src_bytes.len() && src_bytes[paren_end] == b'\n' {
            paren_end += 1;
        }
        edits.push(Edit {
            start_offset: term_end,
            end_offset: paren_end,
            replacement: String::new(),
        });
    }

    Correction { edits }
}
