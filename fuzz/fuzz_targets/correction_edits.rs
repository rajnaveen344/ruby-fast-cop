#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/correction.rs"]
mod correction;
#[path = "../../src/correction_metadata.rs"]
mod correction_metadata;
#[path = "../../src/offense.rs"]
mod offense;

use correction::{apply_corrections, try_apply_corrections_detailed};
use offense::{Correction, Location, Offense, Severity};

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }

    let source_len = usize::from(data[0]).min(data.len() - 1);
    let source = String::from_utf8_lossy(&data[1..1 + source_len]).into_owned();
    let mut offenses = Vec::new();
    for chunk in data[source_len + 1..].chunks(5).take(32) {
        if chunk.len() < 5 {
            break;
        }
        let limit = source.len().saturating_add(4).max(1);
        let start = usize::from(u16::from_le_bytes([chunk[0], chunk[1]])) % limit;
        let end = usize::from(u16::from_le_bytes([chunk[2], chunk[3]])) % limit;
        let replacement = char::from(chunk[4]).to_string();
        offenses.push(
            Offense::new(
                "Test/Fuzz",
                "generated correction",
                Severity::Convention,
                Location::new(1, 0, 1, 1),
                "fuzz.rb",
            )
            .with_correction(Correction::replace(start, end, replacement)),
        );
    }

    match try_apply_corrections_detailed(&source, &offenses) {
        Ok(result) => {
            assert!(result.applied_count + result.skipped_count <= offenses.len());
            assert!(
                result
                    .applied_offense_indices
                    .iter()
                    .all(|index| *index < offenses.len())
            );
        }
        Err(_) => assert_eq!(apply_corrections(&source, &offenses), source),
    }
});
