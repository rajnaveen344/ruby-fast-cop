use ruby_fast_cop::{Config, check_source_with_cop_config_and_version};

fn offenses(source: &str, cop: &str, version: (u32, u32, u32)) -> usize {
    let mut config = Config::default();
    config.rubocop_version = Some(version);
    check_source_with_cop_config_and_version(source, "example.rb", cop, &config, 2.7).len()
}

#[test]
fn rubocop_1_57_compatibility_boundaries_match_upstream_behavior() {
    let legacy = (1, 57, 2);
    let modern = (1, 85, 0);

    assert_eq!(offenses("x - 1..2\n", "Lint/AmbiguousRange", legacy), 0);
    assert_eq!(offenses("x - 1..2\n", "Lint/AmbiguousRange", modern), 1);

    assert_eq!(
        offenses(
            "site.theme && site.theme.layouts_path.eql?(base)\n",
            "Style/SafeNavigation",
            legacy,
        ),
        0
    );
    assert_eq!(
        offenses(
            "site.theme && site.theme.layouts_path.eql?(base)\n",
            "Style/SafeNavigation",
            modern,
        ),
        1
    );

    let continuation = "foo. \\\n  bar\n\nsome_method argument\n";
    assert_eq!(
        offenses(continuation, "Style/RedundantLineContinuation", legacy),
        0
    );
    assert_eq!(
        offenses(continuation, "Style/RedundantLineContinuation", modern),
        1
    );

    assert_eq!(
        offenses(
            "@value ||= (configured || fallback)\n",
            "Style/RedundantParentheses",
            legacy,
        ),
        0
    );
    assert_eq!(
        offenses(
            "@value ||= (configured || fallback)\n",
            "Style/RedundantParentheses",
            modern,
        ),
        1
    );
}
