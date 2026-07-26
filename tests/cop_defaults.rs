use ruby_fast_cop::cop_defaults::{
    DISABLED_BY_DEFAULT, PENDING_BY_DEFAULT, UNSAFE, UNSAFE_AUTOCORRECT,
};
use ruby_fast_cop::cops::registry;
use std::collections::HashSet;

fn assert_sorted_unique_and_registered(name: &str, values: &[&str]) {
    assert!(
        values.windows(2).all(|pair| pair[0] < pair[1]),
        "{name} must be sorted and duplicate-free"
    );
    for cop in values {
        assert!(
            registry::is_registered(cop),
            "{name} contains unregistered cop {cop}"
        );
    }
}

#[test]
fn generated_defaults_cover_the_pinned_rubocop_tables() {
    assert_eq!(DISABLED_BY_DEFAULT.len(), 54);
    assert_eq!(PENDING_BY_DEFAULT.len(), 158);
    assert_eq!(UNSAFE_AUTOCORRECT.len(), 53);
    assert_eq!(UNSAFE.len(), 80);

    assert_sorted_unique_and_registered("DISABLED_BY_DEFAULT", DISABLED_BY_DEFAULT);
    assert_sorted_unique_and_registered("PENDING_BY_DEFAULT", PENDING_BY_DEFAULT);
    assert_sorted_unique_and_registered("UNSAFE_AUTOCORRECT", UNSAFE_AUTOCORRECT);
    assert_sorted_unique_and_registered("UNSAFE", UNSAFE);

    let disabled = DISABLED_BY_DEFAULT.iter().copied().collect::<HashSet<_>>();
    assert!(
        PENDING_BY_DEFAULT.iter().all(|cop| !disabled.contains(cop)),
        "disabled and pending tables must be disjoint"
    );
    assert_eq!(
        registry::registered_names().len() - DISABLED_BY_DEFAULT.len() - PENDING_BY_DEFAULT.len(),
        394,
        "enabled-by-default count must cover the remaining registry"
    );
}
