//! Autocorrection application logic.
//!
//! Uses a Ruff-style forward-walk algorithm: sort edits ascending by offset,
//! walk forward with a cursor, copy unchanged gaps, apply replacements, skip overlaps.

use crate::offense::Offense;
use std::collections::{HashMap, HashSet};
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
    try_apply_corrections_detailed_for_version(source, offenses, (1, 85, 0))
}

/// Version-aware correction application used by configured file runs.
pub fn try_apply_corrections_detailed_for_version(
    source: &str,
    offenses: &[Offense],
    rubocop_version: (u32, u32, u32),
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
            let correction = offense.correction.as_ref()?;
            let edits: Vec<_> = correction
                .edits
                .iter()
                .filter(|edit| edit.start_offset != edit.end_offset || !edit.replacement.is_empty())
                .map(|edit| {
                    (
                        edit.start_offset,
                        edit.end_offset,
                        edit.replacement.as_str(),
                    )
                })
                .collect();
            (!edits.is_empty()).then_some((index, offense.cop_name.as_str(), edits))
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

    // RuboCop merges one atomic corrector per cop in runtime registry order.
    // Rust corrections are already flattened edit groups, so retain the
    // existing source-order priority within each cop.
    let mut unknown_cop_order = HashMap::new();
    for (_, cop_name, _) in &sorted_groups {
        if crate::correction_metadata::cop_order(cop_name) == usize::MAX {
            let next_order = unknown_cop_order.len();
            unknown_cop_order.entry(*cop_name).or_insert(next_order);
        }
    }
    sorted_groups.sort_by_key(|(offense_index, cop_name, edits)| {
        let core_order = crate::correction_metadata::cop_order(cop_name);
        (
            core_order == usize::MAX,
            if core_order == usize::MAX {
                unknown_cop_order[cop_name]
            } else {
                core_order
            },
            edits.first().map(|edit| edit.0).unwrap_or(usize::MAX),
            *offense_index,
        )
    });

    let mut accepted: Vec<(usize, usize, &str)> = Vec::new();
    let mut applied_offense_indices = Vec::new();
    let mut skipped_count = 0usize;
    let mut skipped_cops: HashSet<&str> = HashSet::new();
    let mut group_index = 0usize;
    while group_index < sorted_groups.len() {
        let cop_name = sorted_groups[group_index].1;
        let cop_start = group_index;
        while group_index < sorted_groups.len() && sorted_groups[group_index].1 == cop_name {
            group_index += 1;
        }
        let cop_groups = &sorted_groups[cop_start..group_index];

        if skipped_cops.contains(cop_name) {
            skipped_count += cop_groups
                .iter()
                .map(|(_, _, edits)| edits.len())
                .sum::<usize>();
            continue;
        }

        // Build the cop-local corrector first. A clobber inside one cop drops
        // the later offense group but retains earlier registered edits.
        let mut cop_edits = Vec::new();
        let mut cop_offense_indices = Vec::new();
        let mut cop_edit_count = 0usize;
        for (offense_index, _, edits) in cop_groups {
            if flattened_groups_conflict(edits, &cop_edits) {
                skipped_count += edits.len();
                continue;
            }
            cop_offense_indices.push(*offense_index);
            cop_edit_count += edits.len();
            append_raw_unique_edits(&mut cop_edits, edits);
        }

        if cop_edits.is_empty() {
            continue;
        }

        // TreeRewriter#merge! is transactional: one clobber rejects the later
        // cop's entire corrector, including its otherwise-disjoint edits.
        if correction_conflicts(&cop_edits, &accepted) {
            skipped_count += cop_edit_count;
            continue;
        }

        applied_offense_indices.extend(cop_offense_indices);
        merge_cop_edits(&mut accepted, &cop_edits);
        skipped_cops.extend(
            autocorrect_incompatible_with(cop_name, rubocop_version)
                .iter()
                .copied(),
        );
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

fn autocorrect_incompatible_with(
    cop_name: &str,
    rubocop_version: (u32, u32, u32),
) -> &'static [&'static str] {
    // ClassStructure removes the offending node through its line end.
    // TreeRewriter swallows insert-after edits at that boundary, so both the
    // empty-line and mutable-constant correctors are deferred to the next pass.
    if cop_name == "Layout/ClassStructure" {
        return &[
            "Layout/EmptyLinesAfterModuleInclusion",
            "Style/MutableConstant",
        ];
    }

    if rubocop_version <= (1, 57, u32::MAX) {
        return match cop_name {
            "Naming/BlockForwarding" => &["Lint/AmbiguousOperator"],
            "Layout/LineContinuationLeadingSpace"
            | "Layout/SingleLineBlockChain"
            | "Layout/SpaceInsideBlockBraces"
            | "Style/ArgumentsForwarding"
            | "Style/BlockDelimiters"
            | "Style/MapToHash"
            | "Style/RedundantBegin" => &[],
            _ => crate::correction_metadata::autocorrect_incompatible_with(cop_name),
        };
    }

    if rubocop_version >= (1, 88, 0) {
        return match cop_name {
            "Style/ArgumentsForwarding" => {
                &["Naming/BlockForwarding", "Style/MethodDefParentheses"]
            }
            "Style/IfUnlessModifier" => &["Style/Next", "Style/SoleNestedConditional"],
            "Style/MethodDefParentheses" => &["Style/ArgumentsForwarding"],
            _ => crate::correction_metadata::autocorrect_incompatible_with(cop_name),
        };
    }

    crate::correction_metadata::autocorrect_incompatible_with(cop_name)
}

fn flattened_groups_conflict(
    candidate: &[(usize, usize, &str)],
    accepted: &[(usize, usize, &str)],
) -> bool {
    candidate.iter().any(|(start, end, replacement)| {
        accepted
            .iter()
            .any(|(accepted_start, accepted_end, accepted_replacement)| {
                if *end <= *accepted_start || *accepted_end <= *start {
                    return false;
                }
                !(*start == *accepted_start
                    && *end == *accepted_end
                    && *replacement == *accepted_replacement
                    && *start != *end)
            })
    })
}

fn correction_conflicts(
    candidate: &[(usize, usize, &str)],
    accepted: &[(usize, usize, &str)],
) -> bool {
    candidate.iter().any(|candidate_edit| {
        accepted
            .iter()
            .any(|edit| edits_conflict(candidate_edit, edit))
    })
}

fn edits_conflict(left: &(usize, usize, &str), right: &(usize, usize, &str)) -> bool {
    if left.1 <= right.0 || right.1 <= left.0 {
        return false;
    }
    if is_deletion(left) && is_deletion(right) {
        return false;
    }
    if left.0 == right.0 && left.1 == right.1 && left.2 == right.2 && left.0 != left.1 {
        return false;
    }

    match (is_deletion(left), is_deletion(right)) {
        (true, false) => !range_contains(right, left),
        (false, true) => !range_contains(left, right),
        (false, false) => true,
        (true, true) => false,
    }
}

fn is_deletion(edit: &(usize, usize, &str)) -> bool {
    edit.0 != edit.1 && edit.2.is_empty()
}

fn range_contains(outer: &(usize, usize, &str), inner: &(usize, usize, &str)) -> bool {
    outer.0 <= inner.0 && outer.1 >= inner.1
}

fn merge_cop_edits<'a>(
    target: &mut Vec<(usize, usize, &'a str)>,
    edits: &[(usize, usize, &'a str)],
) {
    let mut newly_accepted = Vec::new();
    for edit in edits {
        // Exact duplicate non-zero-width edits are already represented.
        // Same-position zero-width inserts remain distinct operations.
        if edit.0 != edit.1
            && target
                .iter()
                .any(|item| item.0 == edit.0 && item.1 == edit.1 && item.2 == edit.2)
        {
            continue;
        }

        if is_deletion(edit) {
            if target
                .iter()
                .any(|accepted| !is_deletion(accepted) && range_contains(accepted, edit))
            {
                // A deletion nested inside a replacement has no additional
                // output effect but is accepted by TreeRewriter.
                continue;
            }
            let mut fused = *edit;
            target.retain(|accepted| {
                if is_deletion(accepted) && accepted.0 < fused.1 && fused.0 < accepted.1 {
                    fused.0 = fused.0.min(accepted.0);
                    fused.1 = fused.1.max(accepted.1);
                    false
                } else {
                    true
                }
            });
            newly_accepted.push(fused);
            continue;
        }

        // A replacement that contains earlier deletions swallows them.
        target.retain(|accepted| !(is_deletion(accepted) && range_contains(edit, accepted)));
        newly_accepted.push(*edit);
    }
    target.extend(newly_accepted);
}

fn append_raw_unique_edits<'a>(
    target: &mut Vec<(usize, usize, &'a str)>,
    edits: &[(usize, usize, &'a str)],
) {
    for edit in edits {
        if edit.0 != edit.1
            && target
                .iter()
                .any(|item| item.0 == edit.0 && item.1 == edit.1 && item.2 == edit.2)
        {
            continue;
        }
        target.push(*edit);
    }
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
        make_named_offense("Test/Cop", correction)
    }

    fn make_named_offense(cop_name: &str, correction: Correction) -> Offense {
        Offense::new(
            cop_name,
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

    #[test]
    fn rubocop_registry_order_wins_cross_cop_conflicts() {
        let source = "abcdefghij";
        let offenses = vec![
            make_named_offense(
                "Style/ZeroLengthPredicate",
                Correction::replace(2, 7, "style"),
            ),
            make_named_offense(
                "Layout/AccessModifierIndentation",
                Correction::replace(2, 7, "layout"),
            ),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "ablayouthij");
        assert_eq!(result.applied_offense_indices, vec![1]);
    }

    #[test]
    fn cross_cop_merge_rejects_later_cop_atomically() {
        let source = "abcdefghij";
        let offenses = vec![
            make_named_offense(
                "Layout/AccessModifierIndentation",
                Correction::replace(2, 5, "layout"),
            ),
            make_named_offense(
                "Style/ZeroLengthPredicate",
                Correction::replace(3, 6, "conflict"),
            ),
            make_named_offense(
                "Style/ZeroLengthPredicate",
                Correction::replace(8, 10, "otherwise-disjoint"),
            ),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "ablayoutfghij");
        assert_eq!(result.applied_offense_indices, vec![0]);
    }

    #[test]
    fn crossing_deletions_fuse_like_rubocop_tree_rewriter() {
        let source = "abcdefghij";
        let offenses = vec![
            make_named_offense("Layout/AccessModifierIndentation", Correction::delete(2, 6)),
            make_named_offense("Style/ZeroLengthPredicate", Correction::delete(4, 8)),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "abij");
        assert_eq!(result.applied_offense_indices, vec![0, 1]);
    }

    #[test]
    fn outer_replacement_swallows_nested_deletion_in_either_order() {
        let source = "abcdefghij";
        let replacement_first = vec![
            make_named_offense(
                "Layout/AccessModifierIndentation",
                Correction::replace(2, 8, "outer"),
            ),
            make_named_offense("Style/ZeroLengthPredicate", Correction::delete(4, 6)),
        ];
        let deletion_first = vec![
            make_named_offense("Layout/AccessModifierIndentation", Correction::delete(4, 6)),
            make_named_offense(
                "Style/ZeroLengthPredicate",
                Correction::replace(2, 8, "outer"),
            ),
        ];

        let first = try_apply_corrections_detailed(source, &replacement_first).unwrap();
        let second = try_apply_corrections_detailed(source, &deletion_first).unwrap();

        assert_eq!(first.output, "abouterij");
        assert_eq!(second.output, "abouterij");
        assert_eq!(first.applied_offense_indices, vec![0, 1]);
        assert_eq!(second.applied_offense_indices, vec![0, 1]);
    }

    #[test]
    fn accepted_cop_suppresses_directional_incompatibilities() {
        let source = "abcdefghij";
        let offenses = vec![
            make_named_offense(
                "Style/TrailingCommaInArguments",
                Correction::replace(8, 10, "style"),
            ),
            make_named_offense(
                "Layout/HeredocArgumentClosingParenthesis",
                Correction::replace(0, 2, "layout"),
            ),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "layoutcdefghij");
        assert_eq!(result.applied_offense_indices, vec![1]);
    }

    #[test]
    fn class_structure_defers_empty_line_after_moved_inclusion() {
        let source = "include Foo\nCONST = 1\n";
        let offenses = vec![
            make_named_offense("Layout/ClassStructure", Correction::replace(0, 12, "moved")),
            make_named_offense(
                "Layout/EmptyLinesAfterModuleInclusion",
                Correction::insert(11, "\n"),
            ),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "movedCONST = 1\n");
        assert_eq!(result.applied_offense_indices, vec![0]);
    }

    #[test]
    fn incompatibility_metadata_tracks_supported_rubocop_versions() {
        let source = "abcdefghij";
        let forwarding = vec![
            make_named_offense(
                "Naming/BlockForwarding",
                Correction::replace(0, 2, "naming"),
            ),
            make_named_offense(
                "Style/ArgumentsForwarding",
                Correction::replace(8, 10, "style"),
            ),
        ];

        let old =
            try_apply_corrections_detailed_for_version(source, &forwarding, (1, 57, 2)).unwrap();
        let current =
            try_apply_corrections_detailed_for_version(source, &forwarding, (1, 85, 0)).unwrap();

        assert_eq!(old.output, "namingcdefghstyle");
        assert_eq!(current.output, "namingcdefghij");

        let modifier_next = vec![
            make_named_offense(
                "Style/IfUnlessModifier",
                Correction::replace(0, 2, "modifier"),
            ),
            make_named_offense("Style/Next", Correction::replace(8, 10, "next")),
        ];
        let current =
            try_apply_corrections_detailed_for_version(source, &modifier_next, (1, 85, 0)).unwrap();
        let future =
            try_apply_corrections_detailed_for_version(source, &modifier_next, (1, 88, 2)).unwrap();

        assert_eq!(current.output, "modifiercdefghnext");
        assert_eq!(future.output, "modifiercdefghij");
    }

    #[test]
    fn correction_metadata_covers_every_registered_cop_once() {
        let mut orders = HashSet::new();
        for cop_name in crate::cops::registry::registered_names() {
            let order = crate::correction_metadata::cop_order(cop_name);
            assert_ne!(order, usize::MAX, "missing correction order for {cop_name}");
            assert!(
                orders.insert(order),
                "duplicate correction order for {cop_name}"
            );
        }
    }

    #[test]
    fn unknown_cops_remain_atomic_in_first_seen_order() {
        let source = "abcdefghij";
        let offenses = vec![
            make_named_offense("Plugin/First", Correction::replace(0, 1, "A")),
            make_named_offense("Plugin/Second", Correction::replace(3, 4, "D")),
            make_named_offense("Plugin/First", Correction::replace(6, 7, "G")),
        ];

        let result = try_apply_corrections_detailed(source, &offenses).unwrap();

        assert_eq!(result.output, "AbcDefGhij");
        assert_eq!(result.applied_offense_indices, vec![0, 2, 1]);
    }
}
