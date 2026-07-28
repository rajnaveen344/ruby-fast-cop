use proptest::prelude::*;
use ruby_fast_cop::{
    Correction, Location, Offense, Severity, apply_corrections, try_apply_corrections_detailed,
};

fn offense(correction: Correction) -> Offense {
    Offense::new(
        "Test/Property",
        "generated correction",
        Severity::Convention,
        Location::new(1, 0, 1, 1),
        "property.rb",
    )
    .with_correction(correction)
}

fn boundaries(source: &str) -> Vec<usize> {
    source
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(source.len()))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn non_overlapping_valid_edits_match_a_simple_reference_model(
        characters in prop::collection::vec(any::<char>(), 0..48),
        raw_edits in prop::collection::vec((0usize..64, 0usize..64, ".{0,8}"), 0..24),
    ) {
        let source: String = characters.into_iter().collect();
        let source_boundaries = boundaries(&source);
        let mut edits: Vec<_> = raw_edits
            .into_iter()
            .filter_map(|(left, right, replacement)| {
                let left = source_boundaries[left % source_boundaries.len()];
                let right = source_boundaries[right % source_boundaries.len()];
                let (start, end) = (left.min(right), left.max(right));
                (start < end).then_some((start, end, replacement))
            })
            .collect();
        edits.sort_by_key(|(start, end, _)| (*start, *end));

        let mut cursor = 0;
        edits.retain(|(start, end, _)| {
            if *start < cursor {
                false
            } else {
                cursor = *end;
                true
            }
        });

        let offenses: Vec<_> = edits
            .iter()
            .map(|(start, end, replacement)| {
                offense(Correction::replace(*start, *end, replacement))
            })
            .collect();
        let result = try_apply_corrections_detailed(&source, &offenses).unwrap();

        let mut expected = String::new();
        let mut cursor = 0;
        for (start, end, replacement) in &edits {
            expected.push_str(&source[cursor..*start]);
            expected.push_str(replacement);
            cursor = *end;
        }
        expected.push_str(&source[cursor..]);

        prop_assert_eq!(result.output, expected);
        prop_assert_eq!(result.applied_count, edits.len());
        prop_assert_eq!(result.skipped_count, 0);
        prop_assert_eq!(result.applied_offense_indices, (0..edits.len()).collect::<Vec<_>>());
    }

    #[test]
    fn arbitrary_ranges_never_panic_or_corrupt_on_validation_error(
        characters in prop::collection::vec(any::<char>(), 0..48),
        raw_edits in prop::collection::vec((0usize..96, 0usize..96, ".{0,8}"), 0..32),
    ) {
        let source: String = characters.into_iter().collect();
        let offenses: Vec<_> = raw_edits
            .into_iter()
            .map(|(start, end, replacement)| {
                offense(Correction::replace(start, end, replacement))
            })
            .collect();

        if try_apply_corrections_detailed(&source, &offenses).is_err() {
            prop_assert_eq!(apply_corrections(&source, &offenses), source);
        }
    }
}
