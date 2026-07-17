//! Autocorrection application logic.
//!
//! Uses a Ruff-style forward-walk algorithm: sort edits ascending by offset,
//! walk forward with a cursor, copy unchanged gaps, apply replacements, skip overlaps.

use crate::offense::Offense;
use thiserror::Error;

/// A malformed correction emitted by a cop.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CorrectionError {
    #[error("{cop_name} emitted invalid edit range {start}..{end} for source length {source_len}")]
    InvalidRange {
        cop_name: String,
        start: usize,
        end: usize,
        source_len: usize,
    },
    #[error("{cop_name} emitted edit range {start}..{end} outside UTF-8 character boundaries")]
    InvalidCharBoundary {
        cop_name: String,
        start: usize,
        end: usize,
    },
}

/// Result of applying corrections, with statistics.
#[derive(Debug)]
pub struct CorrectionResult {
    /// The corrected source code.
    pub output: String,
    /// Number of edits successfully applied.
    pub applied_count: usize,
    /// Number of edits skipped due to overlap.
    pub skipped_count: usize,
    /// Offense indices whose correction groups were accepted.
    ///
    /// A correction can contain multiple edits, so this differs from
    /// `applied_count`. Exact-duplicate groups are included because their
    /// shared edit still corrects each associated offense.
    pub applied_offense_indices: Vec<usize>,
}

/// Apply corrections using a forward-walk algorithm (Ruff-style).
///
/// 1. Collect all edits from offenses that have corrections
/// 2. Sort ascending by start_offset (ties broken by end_offset)
/// 3. Walk forward with a cursor, copying unchanged gaps and applying replacements
/// 4. Skip overlapping edits (where start < cursor position)
///
/// # Errors
///
/// Returns [`CorrectionError`] when a cop emits an inverted, out-of-bounds,
/// or non-UTF-8-boundary edit range.
pub fn try_apply_corrections_detailed(
    source: &str,
    offenses: &[Offense],
) -> Result<CorrectionResult, CorrectionError> {
    // Group edits per Correction so we can accept/reject atomically. A Correction
    // is only applied if ALL its edits are non-overlapping with already-accepted
    // edits — otherwise the whole Correction is deferred (multi-pass will retry
    // against fresh source). Avoids the partial-apply pathology where one cop's
    // multi-edit correction loses its dedent step due to a sibling cop's outer
    // edit, leaving a half-corrected output that no later pass repairs.
    let source_bytes = source.as_bytes();
    let groups: Vec<(usize, &str, Vec<(usize, usize, &str)>)> = offenses
        .iter()
        .enumerate()
        .filter_map(|(index, offense)| {
            offense.correction.as_ref().map(|correction| {
                (
                    index,
                    offense.cop_name.as_str(),
                    correction
                        .edits
                        .iter()
                        .map(|edit| {
                            (
                                edit.start_offset,
                                edit.end_offset,
                                edit.replacement.as_str(),
                            )
                        })
                        .collect(),
                )
            })
        })
        .collect();

    if groups.is_empty() {
        return Ok(CorrectionResult {
            output: source.to_string(),
            applied_count: 0,
            skipped_count: 0,
            applied_offense_indices: Vec::new(),
        });
    }

    // Validate every range before accepting any group. Clamping an invalid
    // offset can silently redirect an edit and corrupt a source file.
    let mut sorted_groups = groups;
    for (_, cop_name, g) in &mut sorted_groups {
        for (start, end, _) in g.iter() {
            if start > end || *end > source_bytes.len() {
                return Err(CorrectionError::InvalidRange {
                    cop_name: (*cop_name).to_string(),
                    start: *start,
                    end: *end,
                    source_len: source_bytes.len(),
                });
            }
            if !source.is_char_boundary(*start) || !source.is_char_boundary(*end) {
                return Err(CorrectionError::InvalidCharBoundary {
                    cop_name: (*cop_name).to_string(),
                    start: *start,
                    end: *end,
                });
            }
        }
        g.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    }

    // Order groups by their leftmost edit start so we can stream through source.
    sorted_groups.sort_by_key(|(_, _, g)| g.first().map(|e| e.0).unwrap_or(usize::MAX));

    let mut accepted: Vec<(usize, usize, &str)> = Vec::new();
    let mut applied_offense_indices = Vec::new();
    let mut skipped_count = 0usize;
    for (offense_index, _, g) in &sorted_groups {
        // Conflict if any edit in g overlaps any already-accepted edit, EXCEPT
        // exact duplicates (same range + same replacement) — those re-emit
        // when multiple offenses share a teardown edit (e.g. a block-params
        // strip emitted once per usage by Style/ItBlockParameter). Treat them
        // as a no-op so the rest of the group can still apply.
        let mut conflicts = false;
        for (s, e, r) in g {
            for (as_, ae, ar) in &accepted {
                // Disjoint (touching counts as disjoint).
                if *e <= *as_ || *ae <= *s {
                    continue;
                }
                // Exact duplicate non-zero-width replacement (same range, same
                // text) — re-emission of a shared teardown edit (e.g.
                // Style/ItBlockParameter strips |arg| once per usage). Treat
                // as no-op overlap, not conflict.
                if *s == *as_ && *e == *ae && *r == *ar && *s != *e {
                    continue;
                }
                conflicts = true;
                break;
            }
            if conflicts {
                break;
            }
        }
        if conflicts {
            skipped_count += g.len();
            continue;
        }
        applied_offense_indices.push(*offense_index);
        for edit in g {
            // Drop exact-duplicate non-zero-width edits — already in `accepted`.
            // Zero-width inserts at the same offset are distinct operations
            // (e.g. nested paren wraps in Lint/AmbiguousOperatorPrecedence).
            if edit.0 != edit.1
                && accepted
                    .iter()
                    .any(|a| a.0 == edit.0 && a.1 == edit.1 && a.2 == edit.2)
            {
                continue;
            }
            accepted.push(*edit);
        }
    }

    accepted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut applied_count = 0usize;
    for (start, end, replacement) in &accepted {
        if *start < cursor {
            // Should not happen — non-conflicting acceptance guarantees ordering
            // — but defensively skip rather than corrupt output.
            skipped_count += 1;
            continue;
        }
        if *start > cursor {
            output.push_str(&source[cursor..*start]);
        }
        output.push_str(replacement);
        cursor = *end;
        applied_count += 1;
    }

    if cursor < source_bytes.len() {
        output.push_str(&source[cursor..]);
    }

    Ok(CorrectionResult {
        output,
        applied_count,
        skipped_count,
        applied_offense_indices,
    })
}

/// Apply corrections without panicking on malformed cop output.
///
/// Invalid correction groups leave the source unchanged. Production callers
/// should use [`try_apply_corrections_detailed`] so they can report the error.
pub fn apply_corrections_detailed(source: &str, offenses: &[Offense]) -> CorrectionResult {
    try_apply_corrections_detailed(source, offenses).unwrap_or_else(|_| CorrectionResult {
        output: source.to_string(),
        applied_count: 0,
        skipped_count: offenses
            .iter()
            .filter_map(|offense| offense.correction.as_ref())
            .map(|correction| correction.edits.len())
            .sum(),
        applied_offense_indices: Vec::new(),
    })
}

/// Apply corrections from offenses to produce corrected source code.
///
/// This is a backward-compatible wrapper around `apply_corrections_detailed()`.
pub fn apply_corrections(source: &str, offenses: &[Offense]) -> String {
    apply_corrections_detailed(source, offenses).output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offense::{Correction, Location, Severity};

    fn make_offense(correction: Correction) -> Offense {
        Offense::new(
            "Test/Cop",
            "test message",
            Severity::Convention,
            Location::new(1, 0, 1, 1),
            "test.rb",
        )
        .with_correction(correction)
    }

    #[test]
    fn no_corrections() {
        let source = "hello world";
        let result = apply_corrections_detailed(source, &[]);
        assert_eq!(result.output, "hello world");
        assert_eq!(result.applied_count, 0);
        assert_eq!(result.skipped_count, 0);
        assert!(result.applied_offense_indices.is_empty());
    }

    #[test]
    fn single_replace() {
        let source = "foo bar baz";
        let offenses = vec![make_offense(Correction::replace(4, 7, "qux"))];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "foo qux baz");
        assert_eq!(result.applied_count, 1);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.applied_offense_indices, vec![0]);
    }

    #[test]
    fn multiple_non_overlapping() {
        let source = "aaa bbb ccc";
        let offenses = vec![
            make_offense(Correction::replace(0, 3, "AAA")),
            make_offense(Correction::replace(8, 11, "CCC")),
        ];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "AAA bbb CCC");
        assert_eq!(result.applied_count, 2);
        assert_eq!(result.skipped_count, 0);
    }

    #[test]
    fn overlapping_edits_skip() {
        let source = "abcdefghij";
        // Two edits that overlap: [2..6) and [4..8)
        let offenses = vec![
            make_offense(Correction::replace(2, 6, "XX")),
            make_offense(Correction::replace(4, 8, "YY")),
        ];
        let result = apply_corrections_detailed(source, &offenses);
        // First edit applied: "ab" + "XX" + cursor at 6
        // Second edit starts at 4 < cursor 6, skipped
        // Remainder from 6: "ghij"
        assert_eq!(result.output, "abXXghij");
        assert_eq!(result.applied_count, 1);
        assert_eq!(result.skipped_count, 1);
        assert_eq!(result.applied_offense_indices, vec![0]);
    }

    #[test]
    fn insert_edit() {
        let source = "hello world";
        let offenses = vec![make_offense(Correction::insert(5, " beautiful"))];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "hello beautiful world");
        assert_eq!(result.applied_count, 1);
        assert_eq!(result.skipped_count, 0);
    }

    #[test]
    fn delete_edit() {
        let source = "hello cruel world";
        // Delete " cruel" (bytes 5..11)
        let offenses = vec![make_offense(Correction::delete(5, 11))];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "hello world");
        assert_eq!(result.applied_count, 1);
        assert_eq!(result.skipped_count, 0);
    }

    #[test]
    fn backward_compat_wrapper() {
        let source = "foo bar";
        let offenses = vec![make_offense(Correction::replace(4, 7, "baz"))];
        let output = apply_corrections(source, &offenses);
        assert_eq!(output, "foo baz");
    }

    #[test]
    fn adjacent_edits_no_overlap() {
        let source = "aabbcc";
        // Two edits that are adjacent: [0..2) and [2..4)
        let offenses = vec![
            make_offense(Correction::replace(0, 2, "AA")),
            make_offense(Correction::replace(2, 4, "BB")),
        ];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "AABBcc");
        assert_eq!(result.applied_count, 2);
        assert_eq!(result.skipped_count, 0);
    }

    #[test]
    fn edit_at_end_of_source() {
        let source = "hello";
        let offenses = vec![make_offense(Correction::insert(5, "!"))];
        let result = apply_corrections_detailed(source, &offenses);
        assert_eq!(result.output, "hello!");
        assert_eq!(result.applied_count, 1);
        assert_eq!(result.skipped_count, 0);
    }

    #[test]
    fn rejects_out_of_range_edit_without_clamping() {
        let source = "hello";
        let offenses = vec![make_offense(Correction::replace(2, 99, "x"))];

        let error = try_apply_corrections_detailed(source, &offenses).unwrap_err();

        assert_eq!(
            error,
            CorrectionError::InvalidRange {
                cop_name: "Test/Cop".to_string(),
                start: 2,
                end: 99,
                source_len: 5,
            }
        );
        assert_eq!(apply_corrections(source, &offenses), source);
    }

    #[test]
    fn rejects_non_utf8_boundary_edit_without_panicking() {
        let source = "é";
        let offenses = vec![make_offense(Correction::replace(1, 2, "e"))];

        let error = try_apply_corrections_detailed(source, &offenses).unwrap_err();

        assert_eq!(
            error,
            CorrectionError::InvalidCharBoundary {
                cop_name: "Test/Cop".to_string(),
                start: 1,
                end: 2,
            }
        );
        assert_eq!(apply_corrections(source, &offenses), source);
    }

    #[test]
    fn preserves_order_for_equal_offset_insertions() {
        let source = "x";
        let offenses = vec![
            make_offense(Correction::insert(0, "(")),
            make_offense(Correction::insert(0, "[")),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "([x");
        assert_eq!(result.applied_offense_indices, vec![0, 1]);
    }
}
