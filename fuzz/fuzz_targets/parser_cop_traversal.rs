#![no_main]

use libfuzzer_sys::fuzz_target;
use ruby_fast_cop::cops::{self, Cop};
use std::sync::OnceLock;

static COPS: OnceLock<Vec<Box<dyn Cop>>> = OnceLock::new();

fn all_cops() -> Vec<Box<dyn Cop>> {
    let cops = cops::all();
    assert_eq!(cops.len(), 606, "fuzz target must instantiate every cop");

    let mut names = cops.iter().map(|cop| cop.name()).collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 606, "fuzz target cop names must be unique");
    cops
}

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let cops = COPS.get_or_init(all_cops);
    let offenses = ruby_fast_cop::check_source_with_cops(source, "fuzz.rb", cops);

    for offense in offenses {
        assert!(offense.location.start_byte <= source.len());
        assert!(offense.location.end_byte <= source.len());
        assert!(offense.location.start_byte <= offense.location.end_byte);
        assert!(source.is_char_boundary(offense.location.start_byte));
        assert!(source.is_char_boundary(offense.location.end_byte));
        if let Some(correction) = offense.correction {
            for edit in correction.edits {
                assert!(edit.start_offset <= source.len());
                assert!(edit.end_offset <= source.len());
                assert!(edit.start_offset <= edit.end_offset);
                assert!(source.is_char_boundary(edit.start_offset));
                assert!(source.is_char_boundary(edit.end_offset));
            }
        }
    }
});
