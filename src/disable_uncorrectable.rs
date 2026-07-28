//! RuboCop-compatible `--disable-uncorrectable` todo comment generation.

use crate::Config;
use crate::offense::{Correction, Edit, Offense};
use ruby_prism::{Node, Visit};

pub(crate) fn todo_correction(
    source: &str,
    root: &Node<'_>,
    offense: &Offense,
    config: &Config,
) -> Option<Correction> {
    let offense_start = offense.location.start_byte.min(source.len());
    let offense_end = offense.location.end_byte.min(source.len());
    let comment = format!(" # rubocop:todo {}", offense.cop_name);
    let max_line_length = config.is_cop_enabled("Layout/LineLength").then(|| {
        config
            .get_cop_config("Layout/LineLength")
            .and_then(|cop| cop.max)
            .unwrap_or(120)
    });
    let eol_too_long = max_line_length.is_some_and(|max| {
        source[line_start(source, offense_start)..line_end(source, offense_start)]
            .chars()
            .count()
            + comment.chars().count()
            > max
    });

    let mut collector = MultilineRangeCollector {
        source,
        ranges: Vec::new(),
    };
    collector.visit(root);
    let unbreakable = (offense_start != offense_end)
        .then(|| {
            collector.ranges.into_iter().find(|&(start, end)| {
                offense_start < end
                    && start < offense_end
                    && (eol_too_long
                        || (line_number(source, offense_start) >= line_number(source, start)
                            && line_number(source, offense_start) < line_number(source, end)))
            })
        })
        .flatten();

    if let Some(range) = unbreakable {
        return surround_comment(source, range, &offense.cop_name);
    }
    if eol_too_long {
        return surround_comment(
            source,
            range_by_lines(source, offense_start, offense_end),
            &offense.cop_name,
        );
    }

    Some(Correction::insert(line_end(source, offense_start), comment))
}

fn surround_comment(source: &str, range: (usize, usize), cop_name: &str) -> Option<Correction> {
    let (start, end) = range_by_lines(source, range.0, range.1);
    let whitespace_end = source[start..end]
        .char_indices()
        .take_while(|(_, character)| {
            character.is_whitespace() && *character != '\n' && *character != '\r'
        })
        .map(|(offset, character)| offset + character.len_utf8())
        .last()
        .unwrap_or(0);
    let indentation = &source[start..start + whitespace_end];
    let after_newline = if source.as_bytes().get(end) == Some(&b'\r')
        && source.as_bytes().get(end + 1) == Some(&b'\n')
    {
        end + 2
    } else if matches!(source.as_bytes().get(end), Some(b'\n' | b'\r')) {
        end + 1
    } else {
        end
    };
    // RuboCop cannot apply its surrounding corrector when the final covered
    // line has no terminator. Preserve bytes and leave the offense residual.
    if after_newline == end {
        return None;
    }

    Some(Correction {
        edits: vec![
            Edit {
                start_offset: start,
                end_offset: start,
                replacement: format!("{indentation}# rubocop:todo {cop_name}\n"),
            },
            Edit {
                start_offset: after_newline,
                end_offset: after_newline,
                replacement: format!("{indentation}# rubocop:enable {cop_name}\n"),
            },
        ],
    })
}

fn range_by_lines(source: &str, start: usize, end: usize) -> (usize, usize) {
    let start = line_start(source, start.min(source.len()));
    let last_offset = if end > start { end - 1 } else { end };
    (start, line_end(source, last_offset.min(source.len())))
}

fn line_start(source: &str, offset: usize) -> usize {
    source.as_bytes()[..offset.min(source.len())]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |newline| newline + 1)
}

fn line_end(source: &str, offset: usize) -> usize {
    let offset = offset.min(source.len());
    let newline = source.as_bytes()[offset..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(source.len(), |relative| offset + relative);
    if source.as_bytes().get(newline.wrapping_sub(1)) == Some(&b'\r') {
        newline - 1
    } else {
        newline
    }
}

fn line_number(source: &str, offset: usize) -> usize {
    source.as_bytes()[..offset.min(source.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

struct MultilineRangeCollector<'a> {
    source: &'a str,
    ranges: Vec<(usize, usize)>,
}

impl MultilineRangeCollector<'_> {
    fn add_string(
        &mut self,
        location: ruby_prism::Location<'_>,
        opening: Option<ruby_prism::Location<'_>>,
        closing: Option<ruby_prism::Location<'_>>,
        interpolated: bool,
    ) {
        let start = location.start_offset();
        let mut end = location.end_offset();
        let heredoc = opening
            .as_ref()
            .is_some_and(|location| location.as_slice().starts_with(b"<<"));
        if heredoc {
            if let Some(closing) = closing {
                end = closing.end_offset();
            }
            self.ranges.push((start, end));
        } else if string_continuation(&self.source[start..end]) {
            self.ranges.push(range_by_lines(self.source, start, end));
        } else if interpolated && self.source[start..end].contains('\n') {
            self.ranges.push((start, end));
        }
    }
}

impl<'pr> Visit<'pr> for MultilineRangeCollector<'_> {
    fn visit_string_node(&mut self, node: &ruby_prism::StringNode<'pr>) {
        self.add_string(
            node.location(),
            node.opening_loc(),
            node.closing_loc(),
            false,
        );
        ruby_prism::visit_string_node(self, node);
    }

    fn visit_interpolated_string_node(&mut self, node: &ruby_prism::InterpolatedStringNode<'pr>) {
        self.add_string(
            node.location(),
            node.opening_loc(),
            node.closing_loc(),
            true,
        );
        ruby_prism::visit_interpolated_string_node(self, node);
    }

    fn visit_x_string_node(&mut self, node: &ruby_prism::XStringNode<'pr>) {
        self.add_string(
            node.location(),
            Some(node.opening_loc()),
            Some(node.closing_loc()),
            false,
        );
        ruby_prism::visit_x_string_node(self, node);
    }

    fn visit_interpolated_x_string_node(
        &mut self,
        node: &ruby_prism::InterpolatedXStringNode<'pr>,
    ) {
        self.add_string(
            node.location(),
            Some(node.opening_loc()),
            Some(node.closing_loc()),
            false,
        );
        ruby_prism::visit_interpolated_x_string_node(self, node);
    }

    fn visit_array_node(&mut self, node: &ruby_prism::ArrayNode<'pr>) {
        if node.opening_loc().is_some_and(|location| {
            matches!(
                location.as_slice().get(..2),
                Some(b"%w" | b"%W" | b"%i" | b"%I")
            )
        }) {
            let location = node.location();
            self.ranges
                .push((location.start_offset(), location.end_offset()));
        }
        ruby_prism::visit_array_node(self, node);
    }
}

fn string_continuation(source: &str) -> bool {
    source
        .as_bytes()
        .iter()
        .rev()
        .skip_while(|byte| byte.is_ascii_whitespace())
        .next()
        == Some(&b'\\')
}

#[cfg(test)]
mod tests {
    use super::{line_end, range_by_lines};

    #[test]
    fn line_ranges_preserve_crlf_boundaries() {
        let source = "one\r\ntwo\r\nthree";
        assert_eq!(line_end(source, 1), 3);
        assert_eq!(range_by_lines(source, 5, 8), (5, 8));
    }
}
