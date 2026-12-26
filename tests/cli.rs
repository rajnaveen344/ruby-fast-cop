use serde_yaml::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_TEMP_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ruby-fast-cop-{name}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, contents).unwrap();
        path
    }

    fn write_bytes(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .args(args)
        .env_remove("RUBOCOP_OPTS")
        .output()
        .unwrap()
}

fn run_in(cwd: &Path, args: &[&str], rubocop_opts: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"));
    command.current_dir(cwd).args(args);
    match rubocop_opts {
        Some(value) => {
            command.env("RUBOCOP_OPTS", value);
        }
        None => {
            command.env_remove("RUBOCOP_OPTS");
        }
    }
    command.output().unwrap()
}

fn run_in_with_config_homes(cwd: &Path, args: &[&str], home: &Path, xdg: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .current_dir(cwd)
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg)
        .env_remove("RUBOCOP_OPTS")
        .output()
        .unwrap()
}

#[test]
fn help_output_matches_snapshot() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        include_str!("snapshots/cli_help.txt")
    );
}

#[test]
fn show_cops_reports_effective_bundled_and_local_config() {
    let temp = TempDir::new("show-cops-effective-config");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Layout/LineLength:\n  Enabled: true\n  Max: 91\n  AllowedPatterns:\n    - custom$\n",
    );

    let output = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--show-cops",
            "Layout/LineLength",
            "--config",
            config.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let shown: serde_yaml::Value = serde_yaml::from_slice(&output.stdout).unwrap();
    let line_length = &shown["Layout/LineLength"];
    assert_eq!(line_length["Enabled"], true);
    assert_eq!(line_length["Max"], 91);
    assert_eq!(line_length["AllowedPatterns"][0], "custom$");
    assert!(
        line_length["Description"].as_str().is_some(),
        "bundled defaults must remain visible beside local overrides"
    );

    let syntax = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--show-cops",
            "Lint/Syntax",
            "--config",
            config.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(syntax.status.code(), Some(0));
    let shown: serde_yaml::Value = serde_yaml::from_slice(&syntax.stdout).unwrap();
    assert_eq!(
        shown["Lint/Syntax"]["Enabled"], true,
        "mandatory syntax cop must survive DisabledByDefault"
    );

    let home = temp.path.join("home");
    let xdg = temp.path.join("xdg");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&xdg).unwrap();
    let configless = TempDir::new("show-cops-configless-defaults");
    let output = run_in_with_config_homes(
        &configless.path,
        &["--no-warnings", "--show-cops=Layout/LineLength"],
        &home,
        &xdg,
    );
    assert_eq!(output.status.code(), Some(0));
    let shown: serde_yaml::Value = serde_yaml::from_slice(&output.stdout).unwrap();
    assert_eq!(shown["Layout/LineLength"]["Max"], 120);
    assert_eq!(shown["Layout/LineLength"]["Enabled"], true);
}

#[test]
fn show_cops_supports_rubocop_wildcards() {
    let temp = TempDir::new("show-cops-wildcard");
    let output = run_in(&temp.path, &["--no-warnings", "--show-cops=Layout/*"], None);
    assert_eq!(output.status.code(), Some(0));
    let shown: serde_yaml::Value = serde_yaml::from_slice(&output.stdout).unwrap();
    let mapping = shown.as_mapping().unwrap();
    assert!(mapping.contains_key("Layout/LineLength"));
    assert!(
        mapping
            .keys()
            .all(|key| { key.as_str().is_some_and(|name| name.starts_with("Layout/")) })
    );
}

#[test]
fn show_docs_url_matches_rubocop_contract() {
    let temp = TempDir::new("show-docs-url");

    let base = run_in(&temp.path, &["--show-docs-url"], None);
    assert_eq!(base.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(base.stdout).unwrap(),
        "https://docs.rubocop.org/rubocop\n\n"
    );

    let selected = run_in(
        &temp.path,
        &[
            "--show-docs-url",
            "Style/StringLiterals,Does/NotExist,Layout/LineLength",
        ],
        None,
    );
    assert_eq!(selected.status.code(), Some(0));
    assert!(selected.stderr.is_empty());
    assert_eq!(
        String::from_utf8(selected.stdout).unwrap(),
        "https://docs.rubocop.org/rubocop/cops_style.html#stylestringliterals\n\
         https://docs.rubocop.org/rubocop/cops_layout.html#layoutlinelength\n\n"
    );

    let wildcard = run_in(&temp.path, &["--show-docs-url=Layout/*"], None);
    assert_eq!(wildcard.status.code(), Some(0));
    assert!(wildcard.stdout.is_empty());
}

#[test]
fn parser_supports_attached_values_and_option_termination() {
    let temp = TempDir::new("parser-contract");
    let config = temp.write(
        "config with spaces.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let source = temp.write("-sample.rb", "def value\n  return 1\nend\n");
    let config_arg = format!("--config={}", config.display());
    let output = run(&[
        "--no-warnings",
        &config_arg,
        "--format=json",
        "--only=Style/RedundantReturn",
        "--",
        source.to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(
        report["files"][0]["offenses"][0]["cop_name"],
        "Style/RedundantReturn"
    );
}

#[test]
fn each_file_uses_nearest_config_unless_explicit_config_overrides() {
    let temp = TempDir::new("per-file-config");
    let root_config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    temp.write("root.rb", "def root_value\n  return 1\nend\n");
    let nested = temp.path.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        nested.join(".rubocop.yml"),
        "AllCops:\n  DisabledByDefault: true\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 1\n",
    )
    .unwrap();
    fs::write(
        nested.join("nested.rb"),
        "def nested_value\n  first = 1\n  second = 2\n  return second\nend\n",
    )
    .unwrap();

    let discovered = run_in(
        &temp.path,
        &["--no-warnings", "--format", "json", "."],
        None,
    );
    assert_eq!(discovered.status.code(), Some(1));
    let discovered_json = json(&discovered);
    let discovered_cops: Vec<_> = discovered_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .flat_map(|file| file["offenses"].as_sequence().unwrap())
        .map(|offense| offense["cop_name"].as_str().unwrap())
        .collect();
    assert!(discovered_cops.contains(&"Style/RedundantReturn"));
    assert!(discovered_cops.contains(&"Metrics/MethodLength"));
    assert_eq!(
        discovered_cops
            .iter()
            .filter(|cop| **cop == "Style/RedundantReturn")
            .count(),
        1,
        "nested file must not reuse root cop selection"
    );

    let nested_direct = run_in(
        &temp.path,
        &["--no-warnings", "--format", "json", "nested/nested.rb"],
        None,
    );
    let nested_json = json(&nested_direct);
    let nested_offenses = nested_json["files"][0]["offenses"].as_sequence().unwrap();
    assert!(
        nested_offenses
            .iter()
            .any(|offense| offense["cop_name"] == "Metrics/MethodLength")
    );
    assert!(
        nested_offenses
            .iter()
            .all(|offense| offense["cop_name"] != "Style/RedundantReturn")
    );

    let explicit = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            root_config.to_str().unwrap(),
            "--format",
            "json",
            ".",
        ],
        None,
    );
    assert_eq!(explicit.status.code(), Some(1));
    let explicit_json = json(&explicit);
    let explicit_cops: Vec<_> = explicit_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .flat_map(|file| file["offenses"].as_sequence().unwrap())
        .map(|offense| offense["cop_name"].as_str().unwrap())
        .collect();
    assert_eq!(
        explicit_cops
            .iter()
            .filter(|cop| **cop == "Style/RedundantReturn")
            .count(),
        2
    );
    assert!(!explicit_cops.contains(&"Metrics/MethodLength"));
}

#[test]
fn malformed_nested_config_is_a_tool_error() {
    let temp = TempDir::new("malformed-nested-config");
    temp.write(".rubocop.yml", "AllCops:\n  DisabledByDefault: true\n");
    temp.write("root.rb", "value = 1\n");
    let nested = temp.path.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join(".rubocop.yml"), "AllCops: [\n").unwrap();
    fs::write(nested.join("nested.rb"), "value = 1\n").unwrap();

    let output = run_in(&temp.path, &["--no-warnings", "."], None);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Error loading config"));
}

#[test]
fn config_discovery_stops_at_project_root_and_uses_rubocop_fallback_order() {
    let temp = TempDir::new("config-fallback");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 100\n",
    );
    let project = temp.path.join("project");
    let home = temp.path.join("home");
    let xdg = temp.path.join("xdg");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(home.join(".config")).unwrap();
    fs::create_dir_all(xdg.join("rubocop")).unwrap();
    fs::write(project.join("Gemfile"), "source 'https://rubygems.org'\n").unwrap();
    fs::write(
        project.join("sample.rb"),
        "def sample\n  first = 1\n  second = 2\nend\n",
    )
    .unwrap();
    fs::write(
        xdg.join("rubocop/config.yml"),
        "Metrics/MethodLength:\n  Max: 1\n",
    )
    .unwrap();

    let args = [
        "--no-warnings",
        "--only",
        "Metrics/MethodLength",
        "--format",
        "json",
        ".",
    ];
    let xdg_fallback = run_in_with_config_homes(&project, &args, &home, &xdg);
    assert_eq!(xdg_fallback.status.code(), Some(1));
    assert_eq!(
        json(&xdg_fallback)["summary"]["offense_count"].as_i64(),
        Some(1),
        "search must stop at project Gemfile instead of loading parent .rubocop.yml"
    );

    fs::write(
        home.join(".rubocop.yml"),
        "Metrics/MethodLength:\n  Max: 100\n",
    )
    .unwrap();
    let home_precedes_xdg = run_in_with_config_homes(&project, &args, &home, &xdg);
    assert_eq!(home_precedes_xdg.status.code(), Some(0));

    fs::create_dir_all(project.join(".config/rubocop")).unwrap();
    fs::write(
        project.join(".config/rubocop/config.yml"),
        "Metrics/MethodLength:\n  Max: 1\n",
    )
    .unwrap();
    fs::write(
        project.join(".config/.rubocop.yml"),
        "Metrics/MethodLength:\n  Max: 100\n",
    )
    .unwrap();
    let project_dot_config = run_in_with_config_homes(&project, &args, &home, &xdg);
    assert_eq!(
        project_dot_config.status.code(),
        Some(0),
        "project .config/.rubocop.yml must precede project XDG and user configs"
    );

    fs::remove_file(project.join(".config/.rubocop.yml")).unwrap();
    let project_xdg = run_in_with_config_homes(&project, &args, &home, &xdg);
    assert_eq!(
        project_xdg.status.code(),
        Some(1),
        "project .config/rubocop/config.yml must precede user configs"
    );

    fs::remove_file(project.join(".config/rubocop/config.yml")).unwrap();
    fs::remove_file(home.join(".rubocop.yml")).unwrap();
    fs::remove_file(project.join("Gemfile")).unwrap();
    fs::write(project.join("gems.rb"), "source 'https://rubygems.org'\n").unwrap();
    fs::create_dir_all(home.join(".config/rubocop")).unwrap();
    fs::write(
        home.join(".config/rubocop/config.yml"),
        "Metrics/MethodLength:\n  Max: 1\n",
    )
    .unwrap();
    let default_xdg = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .current_dir(&project)
        .args(args)
        .env("HOME", &home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("RUBOCOP_OPTS")
        .output()
        .unwrap();
    assert_eq!(
        default_xdg.status.code(),
        Some(1),
        "gems.rb must bound discovery and default XDG must resolve under HOME"
    );
}

#[test]
fn nested_config_inherits_only_root_all_cops_excludes_unless_config_is_explicit() {
    let temp = TempDir::new("parent-excludes");
    temp.write("Gemfile", "source 'https://rubygems.org'\n");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  Exclude:\n    - nested/ignored.rb\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 100\n",
    );
    let nested = temp.path.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let nested_config = nested.join(".rubocop.yml");
    fs::write(
        &nested_config,
        "AllCops:\n  DisabledByDefault: true\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 1\n",
    )
    .unwrap();
    let long_method = "def sample\n  first = 1\n  second = 2\nend\n";
    fs::write(nested.join("ignored.rb"), long_method).unwrap();
    fs::write(nested.join("kept.rb"), long_method).unwrap();

    let discovered = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Metrics/MethodLength",
            "--format",
            "json",
            "nested",
        ],
        None,
    );
    assert_eq!(discovered.status.code(), Some(1));
    let discovered_json = json(&discovered);
    assert_eq!(
        discovered_json["summary"]["offense_count"].as_i64(),
        Some(1)
    );
    assert_eq!(
        discovered_json["files"][0]["path"].as_str(),
        Some("nested/kept.rb"),
        "root exclusion must be rebased to the root config and nested cop settings must win"
    );

    let ignored_parent = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--ignore-parent-exclusion",
            "--only",
            "Metrics/MethodLength",
            "--format",
            "json",
            "nested",
        ],
        None,
    );
    assert_eq!(ignored_parent.status.code(), Some(1));
    assert_eq!(
        json(&ignored_parent)["summary"]["offense_count"].as_i64(),
        Some(2)
    );

    let explicit = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            nested_config.to_str().unwrap(),
            "--only",
            "Metrics/MethodLength",
            "--format",
            "json",
            "nested",
        ],
        None,
    );
    assert_eq!(explicit.status.code(), Some(1));
    assert_eq!(
        json(&explicit)["summary"]["offense_count"].as_i64(),
        Some(2),
        "explicit -c must bypass parent AllCops/Exclude inheritance"
    );

    let forced_default = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            nested_config.to_str().unwrap(),
            "--force-default-config",
            "--only",
            "Metrics/MethodLength",
            "--format",
            "json",
            "nested",
        ],
        None,
    );
    assert_eq!(forced_default.status.code(), Some(0));
    assert_eq!(
        json(&forced_default)["summary"]["offense_count"].as_i64(),
        Some(0),
        "--force-default-config must override explicit -c and discovered configs"
    );
}

#[test]
fn explicit_targets_match_rubocop_recognition_and_exclusion_modes() {
    let temp = TempDir::new("explicit-target-selection");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  Include:\n    - '**/*.rb'\n    - '.hidden/**/*.rb'\n  Exclude:\n    - excluded.rb\n  RubyInterpreters:\n    - ruby\n    - fastcop\n\
         Style/RedundantReturn:\n  Enabled: true\n  Exclude:\n    - cop_excluded.rb\n",
    );
    let source = "def value\n  return 1\nend\n";
    let included = temp.write("included.rb", source);
    let excluded = temp.write("excluded.rb", source);
    let cop_excluded = temp.write("cop_excluded.rb", source);
    let unknown = temp.write("unknown.txt", source);
    temp.write("ruby_script", &format!("#!/usr/bin/env ruby\n{source}"));
    temp.write(
        "custom_script",
        &format!("#!/usr/bin/env fastcop\n{source}"),
    );
    fs::create_dir_all(temp.path.join(".hidden")).unwrap();
    fs::write(temp.path.join(".hidden/included.rb"), source).unwrap();
    fs::create_dir_all(temp.path.join(".private")).unwrap();
    fs::write(temp.path.join(".private/ignored.rb"), source).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&temp.path, temp.path.join("loop")).unwrap();

    let explicit_excluded = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            excluded.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(explicit_excluded.status.code(), Some(1));
    assert_eq!(
        json(&explicit_excluded)["summary"]["offense_count"].as_i64(),
        Some(1),
        "explicit files bypass AllCops/Exclude by default"
    );

    let recognized_excluded = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only-recognized-file-types",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            excluded.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(
        recognized_excluded.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&recognized_excluded.stdout)
    );
    assert_eq!(
        json(&recognized_excluded)["summary"]["offense_count"].as_i64(),
        Some(1),
        "recognized-file filtering alone must not apply AllCops/Exclude"
    );

    let forced_excluded = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--force-exclusion",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            excluded.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(forced_excluded.status.code(), Some(0));
    let forced_excluded_json = json(&forced_excluded);
    assert_eq!(
        forced_excluded_json["summary"]["target_file_count"].as_i64(),
        Some(0)
    );

    let explicit_unknown = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            unknown.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(explicit_unknown.status.code(), Some(1));
    assert_eq!(
        json(&explicit_unknown)["summary"]["offense_count"].as_i64(),
        Some(1),
        "explicit files bypass recognized-file filtering by default"
    );

    for flag in ["--only-recognized-file-types", "--force-exclusion"] {
        let filtered_unknown = run_in(
            &temp.path,
            &[
                "--no-warnings",
                flag,
                "--only",
                "Style/RedundantReturn",
                "--format",
                "json",
                unknown.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(filtered_unknown.status.code(), Some(0));
        assert_eq!(
            json(&filtered_unknown)["summary"]["target_file_count"].as_i64(),
            Some(0),
            "{flag} must reject unrecognized explicit files"
        );
    }

    let explicit_cop_excluded = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            cop_excluded.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(explicit_cop_excluded.status.code(), Some(0));
    let explicit_cop_excluded_json = json(&explicit_cop_excluded);
    assert_eq!(
        explicit_cop_excluded_json["summary"]["target_file_count"].as_i64(),
        Some(1)
    );
    assert_eq!(
        explicit_cop_excluded_json["summary"]["offense_count"].as_i64(),
        Some(0),
        "explicit-file bypass must retain per-cop Exclude"
    );

    let directory = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
            ".",
        ],
        None,
    );
    assert_eq!(directory.status.code(), Some(1));
    let directory_json = json(&directory);
    assert_eq!(
        directory_json["summary"]["target_file_count"].as_i64(),
        Some(5),
        "directory discovery must include configured hidden paths and Ruby-shebang executables"
    );
    assert_eq!(directory_json["summary"]["offense_count"].as_i64(), Some(4));
    let paths: Vec<_> = directory_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"included.rb"));
    assert!(paths.contains(&"cop_excluded.rb"));
    assert!(paths.contains(&"ruby_script"));
    assert!(paths.contains(&"custom_script"));
    assert!(paths.contains(&".hidden/included.rb"));
    assert!(!paths.contains(&".private/ignored.rb"));
    assert!(!paths.contains(&"excluded.rb"));
    assert!(!paths.contains(&"unknown.txt"));

    let corrected_explicit = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--autocorrect-all",
            excluded.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(corrected_explicit.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&excluded).unwrap(),
        "def value\n  1\nend\n",
        "explicit-file AllCops/Exclude bypass must also apply during correction"
    );

    // Keep paths live and silence accidental-unused regressions if assertions
    // above are rearranged.
    assert!(included.exists());
}

#[test]
fn department_and_cop_path_scope_match_rubocop_shallow_merge() {
    let temp = TempDir::new("cop-path-scope");
    fs::create_dir_all(temp.path.join("scoped")).unwrap();
    let source = "def value\n  return 1\nend\n";
    let kept = temp.write("scoped/kept.rb", source);
    let excluded = temp.write("scoped/excluded.rb", source);
    let outside = temp.write("outside.rb", source);
    let base = temp.write(
        "base.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style:\n  Include:\n    - scoped/**/*.rb\n  Exclude:\n    - scoped/excluded.rb\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let empty_exclude = temp.write(
        "empty-exclude.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style:\n  Include:\n    - scoped/**/*.rb\n  Exclude:\n    - scoped/excluded.rb\n\
         Style/RedundantReturn:\n  Enabled: true\n  Exclude: []\n",
    );
    let empty_include = temp.write(
        "empty-include.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style:\n  Include:\n    - scoped/**/*.rb\n  Exclude:\n    - scoped/excluded.rb\n\
         Style/RedundantReturn:\n  Enabled: true\n  Include: []\n",
    );

    let run_scope = |config: &Path| {
        run_in(
            &temp.path,
            &[
                "--no-warnings",
                "--config",
                config.to_str().unwrap(),
                "--only",
                "Style/RedundantReturn",
                "--format",
                "json",
                ".",
            ],
            None,
        )
    };

    let inherited = run_scope(&base);
    assert_eq!(inherited.status.code(), Some(1));
    let inherited_json = json(&inherited);
    assert_eq!(
        inherited_json["summary"]["target_file_count"].as_i64(),
        Some(3)
    );
    assert_eq!(inherited_json["summary"]["offense_count"].as_i64(), Some(1));
    let inherited_offense_files: Vec<_> = inherited_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|file| !file["offenses"].as_sequence().unwrap().is_empty())
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(inherited_offense_files, ["scoped/kept.rb"]);

    let overridden_exclude = run_scope(&empty_exclude);
    assert_eq!(overridden_exclude.status.code(), Some(1));
    assert_eq!(
        json(&overridden_exclude)["summary"]["offense_count"].as_i64(),
        Some(2),
        "cop Exclude: [] must override, not inherit, department Exclude"
    );

    let overridden_include = run_scope(&empty_include);
    assert_eq!(overridden_include.status.code(), Some(0));
    assert_eq!(
        json(&overridden_include)["summary"]["offense_count"].as_i64(),
        Some(0),
        "cop Include: [] must override department Include and disable the cop for every file"
    );

    let corrected = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            base.to_str().unwrap(),
            "--only",
            "Style/RedundantReturn",
            "--autocorrect-all",
            ".",
        ],
        None,
    );
    assert_eq!(corrected.status.code(), Some(0));
    assert_eq!(fs::read_to_string(kept).unwrap(), "def value\n  1\nend\n");
    assert_eq!(fs::read_to_string(excluded).unwrap(), source);
    assert_eq!(fs::read_to_string(outside).unwrap(), source);
}

#[test]
fn inherited_config_failures_are_fatal_while_unmatched_globs_are_empty() {
    let temp = TempDir::new("inherited-config-errors");
    let source = temp.write("example.rb", "value = 1\n");
    let missing_file = temp.write("missing-file.yml", "inherit_from: absent.yml\n");
    let unmatched_glob = temp.write(
        "unmatched-glob.yml",
        "inherit_from: absent-*.yml\nAllCops:\n  DisabledByDefault: true\n",
    );
    let missing_gem = temp.write(
        "missing-gem.yml",
        "inherit_gem:\n  ruby-fast-cop-definitely-missing: config/default.yml\n",
    );
    let rubocop_gem = temp.write(
        "rubocop-gem.yml",
        "inherit_gem:\n  rubocop: config/default.yml\n",
    );
    let missing_gem_file = temp.write(
        "missing-gem-file.yml",
        "inherit_gem:\n  rubocop-ast: config/ruby-fast-cop-missing.yml\n",
    );

    let run_config = |config: &Path| {
        run_in(
            &temp.path,
            &[
                "--no-warnings",
                "--config",
                config.to_str().unwrap(),
                source.to_str().unwrap(),
            ],
            None,
        )
    };

    let missing_file = run_config(&missing_file);
    assert_eq!(missing_file.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_file.stderr).contains("absent.yml"),
        "{}",
        String::from_utf8_lossy(&missing_file.stderr)
    );

    let unmatched_glob = run_config(&unmatched_glob);
    assert_eq!(
        unmatched_glob.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&unmatched_glob.stderr)
    );

    let missing_gem = run_config(&missing_gem);
    assert_eq!(missing_gem.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_gem.stderr).contains("Unable to find gem"),
        "{}",
        String::from_utf8_lossy(&missing_gem.stderr)
    );

    let rubocop_gem = run_config(&rubocop_gem);
    assert_eq!(rubocop_gem.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&rubocop_gem.stderr)
            .contains("can't inherit configuration from the rubocop gem"),
        "{}",
        String::from_utf8_lossy(&rubocop_gem.stderr)
    );

    let missing_gem_file = run_config(&missing_gem_file);
    assert_eq!(missing_gem_file.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_gem_file.stderr).contains("ruby-fast-cop-missing.yml"),
        "{}",
        String::from_utf8_lossy(&missing_gem_file.stderr)
    );
}

#[test]
fn duplicate_yaml_keys_warn_and_use_the_last_value() {
    let temp = TempDir::new("duplicate-yaml");
    let config = temp.write(
        ".rubocop.yml",
        r#"AllCops:
  DisabledByDefault: true
Layout/LineLength:
  Enabled: true
  Max: 80
Layout/LineLength:
  Enabled: true
  Max: 100
"#,
    );
    let source = temp.write("example.rb", &format!("value = '{}'\n", "x".repeat(82)));
    let output = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Layout/LineLength",
            "--format",
            "json",
            source.to_str().unwrap(),
        ],
        None,
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        json(&output)["summary"]["offense_count"].as_i64(),
        Some(0),
        "the later duplicate config must win"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("`Layout/LineLength` is concealed by line 6"),
        "{stderr}"
    );
    assert!(stderr.contains(".rubocop.yml:3:"), "{stderr}");
}

#[test]
fn malformed_and_unpermitted_yaml_are_config_errors() {
    let temp = TempDir::new("yaml-errors");
    let source = temp.write("example.rb", "value = 1\n");
    let malformed = temp.write("malformed.yml", "AllCops: [\n");
    let unpermitted = temp.write(
        "unpermitted.yml",
        "Layout/LineLength:\n  Max: !ruby/object:Object {}\n",
    );
    for config in [&malformed, &unpermitted] {
        let output = run_in(
            &temp.path,
            &[
                "--no-warnings",
                "--config",
                config.to_str().unwrap(),
                source.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Error loading config"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn yaml_alias_merge_and_ruby_regexp_configure_cop_behavior() {
    let temp = TempDir::new("yaml-alias-regexp");
    let config = temp.write(
        ".rubocop.yml",
        r#"AllCops:
  DisabledByDefault: true
Naming/MethodName: &shared
  Enabled: false
  AllowedPatterns:
    - !ruby/regexp /^badname$/i
Naming/VariableName:
  <<: *shared
  Enabled: true
"#,
    );
    let source = temp.write("example.rb", "badName = 1\n");
    let output = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Naming/VariableName",
            "--format",
            "json",
            source.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(json(&output)["summary"]["offense_count"].as_i64(), Some(0));
}

#[test]
fn inherit_gem_preserves_yaml_order_and_local_config_wins() {
    let temp = TempDir::new("inherit-gem-order");
    let gem_home = temp.path.join("gem-home");
    let specifications = gem_home.join("specifications");
    fs::create_dir_all(&specifications).unwrap();

    let make_gem = |name: &str, max: usize| {
        let gem_dir = gem_home.join("gems").join(format!("{name}-1.0.0"));
        fs::create_dir_all(gem_dir.join("config")).unwrap();
        fs::write(
            gem_dir.join("config/default.yml"),
            format!("Layout/LineLength:\n  Enabled: true\n  Max: {max}\n"),
        )
        .unwrap();
        fs::write(
            specifications.join(format!("{name}-1.0.0.gemspec")),
            format!(
                "Gem::Specification.new do |spec|\n\
                 spec.name = '{name}'\n\
                 spec.version = '1.0.0'\n\
                 spec.summary = 'fixture'\n\
                 spec.authors = ['fixture']\n\
                 spec.files = []\n\
                 end\n"
            ),
        )
        .unwrap();
    };
    make_gem("ruby-fast-cop-first", 80);
    make_gem("ruby-fast-cop-second", 100);

    let ruby_paths = Command::new("ruby")
        .args(["-e", "puts Gem.path"])
        .output()
        .unwrap();
    assert!(ruby_paths.status.success());
    let mut gem_paths = vec![gem_home.clone()];
    gem_paths.extend(
        String::from_utf8(ruby_paths.stdout)
            .unwrap()
            .lines()
            .map(PathBuf::from),
    );
    let gem_path = std::env::join_paths(gem_paths).unwrap();

    let source = temp.write("example.rb", &format!("value = '{}'\n", "x".repeat(82)));
    let ordered = temp.write(
        "ordered.yml",
        r#"AllCops:
  DisabledByDefault: true
inherit_gem:
  ruby-fast-cop-first: config/default.yml
  ruby-fast-cop-second: config/default.yml
"#,
    );
    let reversed = temp.write(
        "reversed.yml",
        r#"AllCops:
  DisabledByDefault: true
inherit_gem:
  ruby-fast-cop-second: config/default.yml
  ruby-fast-cop-first: config/default.yml
"#,
    );
    let local_override = temp.write(
        "local.yml",
        r#"AllCops:
  DisabledByDefault: true
inherit_gem:
  ruby-fast-cop-first: config/default.yml
  ruby-fast-cop-second: config/default.yml
Layout/LineLength:
  Max: 80
"#,
    );

    let run_config = |config: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
            .current_dir(&temp.path)
            .args([
                "--no-warnings",
                "--config",
                config.to_str().unwrap(),
                "--only",
                "Layout/LineLength",
                "--format",
                "json",
                source.to_str().unwrap(),
            ])
            .env("GEM_HOME", &gem_home)
            .env("GEM_PATH", &gem_path)
            .env_remove("RUBOCOP_OPTS")
            .output()
            .unwrap()
    };

    let ordered = run_config(&ordered);
    assert_eq!(
        ordered.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ordered.stderr)
    );
    assert_eq!(
        json(&ordered)["summary"]["offense_count"].as_i64(),
        Some(0),
        "later inherit_gem entries must override earlier entries"
    );

    let reversed = run_config(&reversed);
    assert_eq!(reversed.status.code(), Some(1));
    assert_eq!(
        json(&reversed)["summary"]["offense_count"].as_i64(),
        Some(1)
    );

    let local_override = run_config(&local_override);
    assert_eq!(local_override.status.code(), Some(1));
    assert_eq!(
        json(&local_override)["summary"]["offense_count"].as_i64(),
        Some(1),
        "the local cop config must override every inherited gem"
    );
}

#[test]
fn explicit_globs_expand_deduplicate_and_use_rubocop_config_scope() {
    let temp = TempDir::new("explicit-globs");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  Exclude:\n    - nested/root_excluded.rb\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    fs::create_dir_all(temp.path.join("nested")).unwrap();
    temp.write(
        "nested/.rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  Exclude:\n    - local_excluded.rb\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let source = "def value\n  return 1\nend\n";
    let kept = temp.write("nested/kept.rb", source);
    temp.write("nested/root_excluded.rb", source);
    temp.write("nested/local_excluded.rb", source);

    let run_glob = |extra: &[&str], targets: &[&str]| {
        let mut args = vec![
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--format",
            "json",
        ];
        args.extend_from_slice(extra);
        args.extend_from_slice(targets);
        run_in(&temp.path, &args, None)
    };

    let default = run_glob(&[], &["nested/*.rb"]);
    assert_eq!(default.status.code(), Some(1));
    assert_eq!(
        json(&default)["summary"]["target_file_count"].as_i64(),
        Some(3)
    );

    let deduplicated = run_glob(&[], &["nested/kept.rb", "nested/*.rb"]);
    assert_eq!(deduplicated.status.code(), Some(1));
    assert_eq!(
        json(&deduplicated)["summary"]["target_file_count"].as_i64(),
        Some(3),
        "overlapping explicit arguments must collapse by absolute path"
    );

    let unmatched = run_glob(&[], &["nested/missing-*.rb"]);
    assert_eq!(unmatched.status.code(), Some(0));
    assert!(unmatched.stderr.is_empty());
    assert_eq!(
        json(&unmatched)["summary"]["target_file_count"].as_i64(),
        Some(0),
        "an unmatched explicit glob is an empty target set, not a missing-file error"
    );

    let forced = run_glob(&["--force-exclusion"], &["nested/*.rb"]);
    assert_eq!(forced.status.code(), Some(1));
    let forced_json = json(&forced);
    let forced_paths: Vec<_> = forced_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(forced_paths.len(), 2);
    assert!(forced_paths.contains(&"nested/kept.rb"));
    assert!(forced_paths.contains(&"nested/local_excluded.rb"));
    assert!(!forced_paths.contains(&"nested/root_excluded.rb"));

    let per_file_forced = run_glob(
        &["--force-exclusion", "--ignore-parent-exclusion"],
        &["nested/*.rb"],
    );
    assert_eq!(per_file_forced.status.code(), Some(1));
    let per_file_json = json(&per_file_forced);
    let per_file_paths: Vec<_> = per_file_json["files"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(per_file_paths.len(), 2);
    assert!(per_file_paths.contains(&"nested/kept.rb"));
    assert!(per_file_paths.contains(&"nested/root_excluded.rb"));
    assert!(!per_file_paths.contains(&"nested/local_excluded.rb"));

    let recognized = run_glob(&["--only-recognized-file-types"], &["nested/*.rb"]);
    assert_eq!(recognized.status.code(), Some(1));
    assert_eq!(
        json(&recognized)["summary"]["target_file_count"].as_i64(),
        Some(3),
        "recognized-only mode must not apply either root or target-file exclusions"
    );

    assert!(kept.exists());
}

fn run_stdin(args: &[&str], source: &str) -> Output {
    run_stdin_bytes(args, source.as_bytes())
}

fn run_stdin_bytes(args: &[&str], source: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .args(args)
        .env_remove("RUBOCOP_OPTS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(source).unwrap();
    child.wait_with_output().unwrap()
}

fn run_json(config: &Path, cop: &str, mode: Option<&str>, paths: &[&Path]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"));
    command
        .args(["--no-warnings", "--format", "json", "--config"])
        .env_remove("RUBOCOP_OPTS")
        .arg(config)
        .args(["--only", cop]);
    if let Some(mode) = mode {
        command.arg(mode);
    }
    for path in paths {
        command.arg(path);
    }
    command.output().unwrap()
}

#[test]
fn default_option_sources_follow_file_env_and_cli_precedence() {
    let temp = TempDir::new("default-option-precedence");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 1\n",
    );
    temp.write(
        ".rubocop",
        "--no-warnings --format json --only Metrics/MethodLength\n",
    );
    temp.write("sample.rb", "def value\n  item = 1\n  return item\nend\n");

    let from_file = run_in(&temp.path, &["sample.rb"], None);
    assert_eq!(from_file.status.code(), Some(1));
    let file_json = json(&from_file);
    assert_eq!(
        file_json["files"][0]["offenses"][0]["cop_name"],
        "Metrics/MethodLength"
    );

    let from_env = run_in(
        &temp.path,
        &["sample.rb"],
        Some("--only Style/RedundantReturn"),
    );
    assert_eq!(from_env.status.code(), Some(1));
    let env_json = json(&from_env);
    assert_eq!(
        env_json["files"][0]["offenses"][0]["cop_name"],
        "Style/RedundantReturn"
    );

    let from_cli = run_in(
        &temp.path,
        &[
            "--only",
            "Metrics/MethodLength",
            "--format",
            "emacs",
            "sample.rb",
        ],
        Some("--only Style/RedundantReturn"),
    );
    assert_eq!(from_cli.status.code(), Some(1));
    let cli_output = String::from_utf8(from_cli.stdout).unwrap();
    assert!(cli_output.contains("Metrics/MethodLength"));
    assert!(!cli_output.contains("Style/RedundantReturn"));
    assert!(!cli_output.starts_with('{'));
}

#[test]
fn malformed_default_option_sources_are_cli_errors() {
    let temp = TempDir::new("malformed-default-options");
    temp.write(".rubocop", "--only 'Style/RedundantReturn\n");
    let file_error = run_in(&temp.path, &[], None);
    assert_eq!(file_error.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&file_error.stderr).contains("Error parsing .rubocop"));

    fs::write(temp.path.join(".rubocop"), "").unwrap();
    let env_error = run_in(&temp.path, &[], Some("--only 'Style/RedundantReturn"));
    assert_eq!(env_error.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&env_error.stderr).contains("Error parsing RUBOCOP_OPTS"));
}

#[test]
fn lint_safe_and_fix_layout_modes_apply_rubocop_selection_rules() {
    let temp = TempDir::new("selection-aliases");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Lint/UselessAssignment:\n  Enabled: true\n\
         Lint/BinaryOperatorWithIdenticalOperands:\n  Enabled: true\n\
         Style/RedundantReturn:\n  Enabled: true\n\
         Layout/TrailingWhitespace:\n  Enabled: true\n\
         Layout/ClassStructure:\n  Enabled: true\n",
    );
    let mixed = temp.write("mixed.rb", "def value\n  unused = 1\n  return 2\nend\n");
    let lint = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--lint",
        mixed.to_str().unwrap(),
    ]);
    assert_eq!(lint.status.code(), Some(1));
    let lint_output = String::from_utf8(lint.stdout).unwrap();
    assert!(lint_output.contains("Lint/UselessAssignment"));
    assert!(!lint_output.contains("Style/RedundantReturn"));

    let unsafe_source = temp.write("unsafe.rb", "result = value == value\n");
    let unsafe_default = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Lint/BinaryOperatorWithIdenticalOperands",
        unsafe_source.to_str().unwrap(),
    ]);
    assert_eq!(unsafe_default.status.code(), Some(1));
    let safe = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Lint/BinaryOperatorWithIdenticalOperands",
        "--safe",
        unsafe_source.to_str().unwrap(),
    ]);
    assert_eq!(safe.status.code(), Some(0));
    assert!(safe.stdout.is_empty());

    let layout_source = temp.write("layout.rb", "value = 1  \n");
    let layout = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--fix-layout",
        layout_source.to_str().unwrap(),
    ]);
    assert_eq!(layout.status.code(), Some(0));
    assert_eq!(fs::read_to_string(layout_source).unwrap(), "value = 1\n");
    let layout_output = String::from_utf8(layout.stdout).unwrap();
    assert!(layout_output.contains("[Corrected] Layout/TrailingWhitespace"));

    let class_source_text =
        "class Foo\n  def instance_method; end\n  def self.class_method; end\nend\n";
    let class_source = temp.write("class_structure.rb", class_source_text);
    let safe_class = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Layout/ClassStructure",
        "--autocorrect",
        class_source.to_str().unwrap(),
    ]);
    assert_eq!(safe_class.status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(&class_source).unwrap(),
        class_source_text
    );

    let fixed_class = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--fix-layout",
        class_source.to_str().unwrap(),
    ]);
    assert_eq!(fixed_class.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(class_source).unwrap(),
        "class Foo\n  def self.class_method; end\n  def instance_method; end\nend\n"
    );
    assert!(
        String::from_utf8_lossy(&fixed_class.stdout).contains("[Corrected] Layout/ClassStructure")
    );
}

#[test]
fn disable_uncorrectable_matches_rubocop_todo_contract() {
    let temp = TempDir::new("disable-uncorrectable");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  TargetRubyVersion: 3.3\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 10\n\
         Naming/VariableName:\n  Enabled: true\n\
         Layout/LineLength:\n  Enabled: true\n  Max: 120\n",
    );
    let virtual_path = temp.path.join("sample.rb");
    let method = "def long\n  1\n  2\n  3\n  4\n  5\n  6\n  7\n  8\n  9\n  10\n  11\nend\n";
    let todo = run_stdin(
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Metrics/MethodLength",
            "--autocorrect",
            "--disable-uncorrectable",
            "--stdin",
            virtual_path.to_str().unwrap(),
        ],
        method,
    );
    assert_eq!(todo.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(todo.stdout).unwrap(),
        format!(
            "{}:1:1: C: [Todo] Metrics/MethodLength: Method has too many lines. [11/10]\n\
             ====================\n\
             def long # rubocop:todo Metrics/MethodLength\n  1\n  2\n  3\n  4\n  5\n  6\n  7\n  8\n  9\n  10\n  11\nend\n",
            virtual_path.display()
        )
    );

    let json_output = run_stdin(
        &[
            "--no-warnings",
            "--format",
            "json",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Metrics/MethodLength",
            "--autocorrect",
            "--disable-uncorrectable",
            "--stdin",
            virtual_path.to_str().unwrap(),
        ],
        method,
    );
    assert_eq!(json_output.status.code(), Some(0));
    let json = json(&json_output);
    assert_eq!(json["files"][0]["offenses"][0]["corrected"], true);
    assert_eq!(json["files"][0]["offenses"][0]["correctable"], true);

    for source in [
        "value = \"#{badVar = 1}\nbar\"\n",
        "value = <<~TEXT\n  #{badVar = 1}\n  bar\nTEXT\n",
        "value = %W(#{badVar = 1}\nbar)\n",
    ] {
        let wrapped = run_stdin(
            &[
                "--no-warnings",
                "--config",
                config.to_str().unwrap(),
                "--only",
                "Naming/VariableName",
                "--autocorrect",
                "--disable-uncorrectable",
                "--stdin",
                virtual_path.to_str().unwrap(),
            ],
            source,
        );
        assert_eq!(wrapped.status.code(), Some(0));
        let stdout = String::from_utf8(wrapped.stdout).unwrap();
        assert!(stdout.contains("[Todo] Naming/VariableName"));
        assert!(stdout.contains("# rubocop:todo Naming/VariableName\nvalue = "));
        assert!(stdout.ends_with("# rubocop:enable Naming/VariableName\n"));
    }

    let short_lines_config = temp.write(
        "short-lines.yml",
        "AllCops:\n  DisabledByDefault: true\n  TargetRubyVersion: 3.3\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 10\n\
         Layout/LineLength:\n  Enabled: true\n  Max: 40\n",
    );
    let surrounded = run_stdin(
        &[
            "--no-warnings",
            "--config",
            short_lines_config.to_str().unwrap(),
            "--only",
            "Metrics/MethodLength",
            "--autocorrect",
            "--disable-uncorrectable",
            "--stdin",
            virtual_path.to_str().unwrap(),
        ],
        method,
    );
    assert_eq!(surrounded.status.code(), Some(0));
    let surrounded = String::from_utf8(surrounded.stdout).unwrap();
    assert!(surrounded.contains(
        "# rubocop:todo Metrics/MethodLength\ndef long\n# rubocop:enable Metrics/MethodLength\n"
    ));

    let disabled_config = temp.write(
        "disabled-autocorrect.yml",
        "AllCops:\n  DisabledByDefault: true\n  TargetRubyVersion: 3.3\n\
         Metrics/MethodLength:\n  Enabled: true\n  Max: 10\n  AutoCorrect: false\n",
    );
    let disabled = run_stdin(
        &[
            "--no-warnings",
            "--config",
            disabled_config.to_str().unwrap(),
            "--only",
            "Metrics/MethodLength",
            "--autocorrect-all",
            "--disable-uncorrectable",
            "--stdin",
            virtual_path.to_str().unwrap(),
        ],
        method,
    );
    assert_eq!(disabled.status.code(), Some(1));
    let disabled = String::from_utf8(disabled.stdout).unwrap();
    assert!(!disabled.contains("[Todo]"));
    assert!(!disabled.contains("rubocop:todo"));

    let missing_autocorrect = run(&["--disable-uncorrectable"]);
    assert_eq!(missing_autocorrect.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(missing_autocorrect.stderr).unwrap(),
        "--disable-uncorrectable can only be used together with --autocorrect.\n"
    );

    let conflicting = run(&["--autocorrect", "--autocorrect-all"]);
    assert_eq!(conflicting.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(conflicting.stderr).unwrap(),
        "Error: Both safe and unsafe autocorrect options are specified, use only one.\n"
    );
}

#[test]
fn pending_cop_flags_override_new_cops_config() {
    let temp = TempDir::new("pending-cop-flags");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: disable\n  TargetRubyVersion: 3.3\n",
    );
    let source = temp.write(
        "sample.rb",
        "# frozen_string_literal: true\n# frozen_string_literal: true\nvalue = 1\n",
    );
    let disabled = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--disable-pending-cops",
        source.to_str().unwrap(),
    ]);
    assert!(!String::from_utf8_lossy(&disabled.stdout).contains("Lint/DuplicateMagicComment"));

    let enabled = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--enable-pending-cops",
        source.to_str().unwrap(),
    ]);
    assert_eq!(enabled.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&enabled.stdout).contains("Lint/DuplicateMagicComment"));
}

#[test]
fn enablement_validation_and_obsolete_cops_match_active_rubocop() {
    let temp = TempDir::new("enablement-obsoletion");
    let source = temp.write("sample.rb", "def has_value?\n  true\nend\n");

    for (name, config, expected) in [
        (
            "conflicting-defaults.yml",
            "AllCops:\n  DisabledByDefault: true\n  EnabledByDefault: true\n",
            "Cops cannot be both enabled by default and disabled by default",
        ),
        (
            "invalid-new-cops.yml",
            "AllCops:\n  NewCops: future\n",
            "invalid future for `NewCops`",
        ),
        (
            "renamed.yml",
            "Layout/AlignArguments:\n  Enabled: true\n",
            "has been renamed to `Layout/ArgumentAlignment`",
        ),
        (
            "removed.yml",
            "Lint/UselessComparison:\n  Enabled: true\n",
            "has been removed",
        ),
        (
            "split.yml",
            "Style/MethodMissing:\n  Enabled: true\n",
            "has been split into multiple cops",
        ),
        (
            "extracted.yml",
            "Performance/CaseWhenSplat:\n  Enabled: true\n",
            "has been extracted to the `rubocop-performance` gem",
        ),
    ] {
        let config = temp.write(name, config);
        let output = run(&[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            source.to_str().unwrap(),
        ]);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{name}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let warning_rename = temp.write(
        "warning-rename.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/PredicateName:\n  Enabled: true\n  ForbiddenPrefixes:\n    - has_\n",
    );
    let warning_output = run(&[
        "--config",
        warning_rename.to_str().unwrap(),
        "--format",
        "json",
        source.to_str().unwrap(),
    ]);
    assert_eq!(warning_output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&warning_output.stderr)
            .contains("has been renamed to `Naming/PredicatePrefix`")
    );
    assert_eq!(
        json(&warning_output)["files"][0]["offenses"][0]["cop_name"],
        "Naming/PredicatePrefix"
    );
}

#[test]
fn unrecognized_config_names_are_strict_unless_explicitly_ignored() {
    let temp = TempDir::new("unrecognized-config");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Mystery:\n  Enabled: true\n\
         Style/RedundantRetun:\n  Enabled: true\n",
    );
    let source = temp.write("sample.rb", "value = 1\n");

    let strict = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        source.to_str().unwrap(),
    ]);
    assert_eq!(strict.status.code(), Some(2));
    let strict_stderr = String::from_utf8_lossy(&strict.stderr);
    assert!(strict_stderr.contains("unrecognized cop or department Mystery"));
    assert!(strict_stderr.contains("unrecognized cop or department Style/RedundantRetun"));
    assert!(strict_stderr.contains("Did you mean `Style/RedundantReturn`"));

    let ignored = run(&[
        "--no-warnings",
        "--ignore-unrecognized-cops",
        "--format",
        "json",
        "--config",
        config.to_str().unwrap(),
        source.to_str().unwrap(),
    ]);
    assert_eq!(ignored.status.code(), Some(0));
    assert_eq!(
        json(&ignored)["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .len(),
        0
    );
    let ignored_stderr = String::from_utf8_lossy(&ignored.stderr);
    assert!(
        ignored_stderr
            .contains("The following cops or departments are not recognized and will be ignored:")
    );
    assert!(ignored_stderr.contains("unrecognized cop or department Mystery"));
    assert!(!ignored_stderr.contains("not yet supported by ruby-fast-cop"));

    let from_environment = run_in(
        &temp.path,
        &[
            "--no-warnings",
            "--format",
            "json",
            source.to_str().unwrap(),
        ],
        Some("--ignore-unrecognized-cops"),
    );
    assert_eq!(from_environment.status.code(), Some(0));
}

#[test]
fn bare_config_cop_names_qualify_or_fail_as_rubocop_does() {
    let temp = TempDir::new("bare-config-cops");
    let source = temp.write("sample.rb", "def value\n  return 1\nend\n");

    let unique = temp.write(
        "unique.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         RedundantReturn:\n  Enabled: true\n",
    );
    let unique_output = run(&[
        "--no-warnings",
        "--format",
        "json",
        "--config",
        unique.to_str().unwrap(),
        source.to_str().unwrap(),
    ]);
    assert_eq!(unique_output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&unique_output.stderr)
            .contains("Warning: no department given for RedundantReturn")
    );
    assert_eq!(
        json(&unique_output)["files"][0]["offenses"][0]["cop_name"],
        "Style/RedundantReturn"
    );

    let ambiguous = temp.write("ambiguous.yml", "MultipleComparison:\n  Enabled: true\n");
    let ambiguous_output = run(&[
        "--no-warnings",
        "--config",
        ambiguous.to_str().unwrap(),
        source.to_str().unwrap(),
    ]);
    assert_eq!(ambiguous_output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&ambiguous_output.stderr);
    assert!(stderr.contains("Ambiguous cop name `MultipleComparison`"));
    assert!(stderr.contains("Lint/MultipleComparison or Style/MultipleComparison"));
}

#[test]
fn enablement_precedence_matrix_matches_rubocop() {
    let temp = TempDir::new("enablement-precedence");
    let source = temp.write(
        "sample.rb",
        "# frozen_string_literal: true\n\
         # frozen_string_literal: true\n\
         def value\n  return 1\nend\n",
    );
    let config_path = temp.path.join(".rubocop.yml");
    let reports = |config: &str, args: &[&str], cop_name: &str| {
        fs::write(&config_path, config).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"));
        command
            .current_dir(&temp.path)
            .args(["--no-warnings", "--format", "json"])
            .args(args)
            .arg(&source);
        let output = command.output().unwrap();
        let output_json = json(&output);
        output_json["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .iter()
            .any(|offense| offense["cop_name"] == cop_name)
    };

    assert!(reports("", &[], "Style/RedundantReturn"));
    assert!(!reports(
        "AllCops:\n  DisabledByDefault: true\n",
        &[],
        "Style/RedundantReturn"
    ));
    assert!(reports(
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
        &[],
        "Style/RedundantReturn"
    ));
    assert!(reports(
        "AllCops:\n  EnabledByDefault: true\n",
        &[],
        "Style/TopLevelMethodDefinition"
    ));
    assert!(reports(
        "AllCops:\n  EnabledByDefault: true\n",
        &[],
        "Lint/DuplicateMagicComment"
    ));
    assert!(!reports(
        "AllCops:\n  EnabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: false\n",
        &[],
        "Style/RedundantReturn"
    ));

    assert!(reports(
        "AllCops:\n  NewCops: enable\n",
        &[],
        "Lint/DuplicateMagicComment"
    ));
    assert!(!reports(
        "AllCops:\n  NewCops: disable\n",
        &[],
        "Lint/DuplicateMagicComment"
    ));
    assert!(reports(
        "AllCops:\n  NewCops: disable\n\
         Lint/DuplicateMagicComment:\n  Enabled: true\n",
        &[],
        "Lint/DuplicateMagicComment"
    ));
    assert!(!reports(
        "AllCops:\n  NewCops: enable\n\
         Lint/DuplicateMagicComment:\n  Enabled: false\n",
        &[],
        "Lint/DuplicateMagicComment"
    ));

    assert!(reports(
        "AllCops:\n  DisabledByDefault: true\n\
         Style:\n  Enabled: false\n\
         Style/RedundantReturn:\n  Enabled: true\n",
        &[],
        "Style/RedundantReturn"
    ));
    assert!(!reports(
        "AllCops:\n  DisabledByDefault: true\n\
         Style:\n  Enabled: true\n\
         Style/RedundantReturn:\n  Enabled: false\n",
        &[],
        "Style/RedundantReturn"
    ));
    assert!(reports(
        "AllCops:\n  DisabledByDefault: true\n",
        &["--only", "Style"],
        "Style/RedundantReturn"
    ));
    assert!(!reports(
        "",
        &["--except", "Style"],
        "Style/RedundantReturn"
    ));
}

fn json(output: &Output) -> Value {
    serde_yaml::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "invalid JSON output: {error}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn cli_failures_exit_two() {
    let unknown = run(&["--definitely-not-a-rubocop-option"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("Unknown option"));

    let no_syntax = run(&["--except", "Lint/Syntax"]);
    assert_eq!(no_syntax.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&no_syntax.stderr).contains("Syntax checking cannot be turned off")
    );

    let missing = run(&["/definitely/missing/ruby-fast-cop.rb"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("No such file or directory"));

    let temp = TempDir::new("invalid-config");
    let config = temp.write(".rubocop.yml", "AllCops: [\n");
    let invalid_config = run(&["--config", config.to_str().unwrap()]);
    assert_eq!(invalid_config.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid_config.stderr).contains("Error loading config"));

    let valid_config = temp.write("valid.yml", "AllCops:\n  NewCops: enable\n");
    let invalid_source = temp.path.join("invalid-utf8.rb");
    fs::write(&invalid_source, [0xff, 0xfe, 0xfd]).unwrap();
    let original = fs::read(&invalid_source).unwrap();
    let invalid_encoding = run(&[
        "--config",
        valid_config.to_str().unwrap(),
        "-A",
        invalid_source.to_str().unwrap(),
    ]);
    assert_eq!(invalid_encoding.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&invalid_encoding.stdout)
            .contains("Invalid byte sequence in utf-8.")
    );
    assert_eq!(fs::read(&invalid_source).unwrap(), original);

    let duplicate_stdin_path = run_stdin(&["--stdin", "virtual.rb", "other.rb"], "");
    assert_eq!(duplicate_stdin_path.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&duplicate_stdin_path.stderr)
            .contains("--stdin requires exactly one path")
    );
}

#[test]
fn stdin_autocorrect_keeps_corrected_source_isolated_with_stderr() {
    let temp = TempDir::new("stdin-stderr");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let virtual_path = temp.path.join("nested").join("sample.rb");
    let output = run_stdin(
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Style/RedundantReturn",
            "--stdin",
            virtual_path.to_str().unwrap(),
            "--autocorrect",
            "--stderr",
        ],
        "def value\n  return 1\nend\n",
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"def value\n  1\nend\n");
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    assert!(diagnostics.contains("[Corrected] Style/RedundantReturn"));
    assert!(diagnostics.contains(&virtual_path.to_string_lossy().into_owned()));
    assert!(diagnostics.ends_with("====================\n"));
}

#[test]
fn stdin_virtual_path_discovers_config_and_controls_excludes() {
    let temp = TempDir::new("stdin-config-discovery");
    temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n  Exclude:\n    - '**/generated.rb'\n",
    );
    let included = temp.path.join("lib").join("sample.rb");
    let included_output = run_stdin(
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--stdin",
            included.to_str().unwrap(),
            "--stderr",
        ],
        "def value\n  return 1\nend\n",
    );
    assert_eq!(included_output.status.code(), Some(1));
    assert!(included_output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&included_output.stderr).contains("Style/RedundantReturn"));

    let excluded = temp.path.join("lib").join("generated.rb");
    let excluded_output = run_stdin(
        &[
            "--no-warnings",
            "--only",
            "Style/RedundantReturn",
            "--stdin",
            excluded.to_str().unwrap(),
            "--stderr",
        ],
        "def value\n  return 1\nend\n",
    );
    assert_eq!(excluded_output.status.code(), Some(0));
    assert!(excluded_output.stdout.is_empty());
    assert!(excluded_output.stderr.is_empty());
}

#[test]
fn stdin_autocorrect_without_stderr_appends_separator_and_source() {
    let temp = TempDir::new("stdin-separator");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let output = run_stdin(
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Style/RedundantReturn",
            "--stdin",
            "virtual.rb",
            "-a",
        ],
        "def value\n  return 1\nend\n",
    );

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let absolute_virtual_path = std::env::current_dir()
        .unwrap()
        .join("virtual.rb")
        .to_string_lossy()
        .into_owned();
    assert!(stdout.contains("[Corrected] Style/RedundantReturn"));
    assert!(stdout.contains(&absolute_virtual_path));
    assert!(stdout.ends_with("====================\ndef value\n  1\nend\n"));
}

#[test]
fn stdin_json_is_an_integration_formatter_and_suppresses_corrected_source() {
    let temp = TempDir::new("stdin-json");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let output = run_stdin(
        &[
            "--no-warnings",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Style/RedundantReturn",
            "--stdin",
            "virtual.rb",
            "--format",
            "json",
            "-a",
            "--stderr",
        ],
        "def value\n  return 1\nend\n",
    );

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    let report: Value = serde_yaml::from_slice(&output.stderr).unwrap();
    assert_eq!(report["summary"]["offense_count"], 1);
    assert_eq!(report["files"][0]["offenses"][0]["corrected"], true);
}

#[test]
fn fail_level_controls_exit_and_display_independently() {
    let temp = TempDir::new("fail-level");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n  Severity: info\n",
    );
    let source = temp.write("sample.rb", "def value\n  return 1\nend\n");
    let base = [
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Style/RedundantReturn",
    ];

    let default = run(&[
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        source.to_str().unwrap(),
    ]);
    assert_eq!(
        default.status.code(),
        Some(0),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&default.stdout),
        String::from_utf8_lossy(&default.stderr)
    );
    assert!(String::from_utf8_lossy(&default.stdout).contains(": I:"));

    let explicit_info = run(&[
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        "--fail-level",
        "I",
        source.to_str().unwrap(),
    ]);
    assert_eq!(explicit_info.status.code(), Some(1));

    let hidden_below_warning = run(&[
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        "--fail-level",
        "warning",
        "--display-only-fail-level-offenses",
        source.to_str().unwrap(),
    ]);
    assert_eq!(hidden_below_warning.status.code(), Some(0));
    assert!(hidden_below_warning.stdout.is_empty());

    let shown_at_info = run(&[
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        "--fail-level",
        "info",
        "--display-only-fail-level-offenses",
        source.to_str().unwrap(),
    ]);
    assert_eq!(shown_at_info.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&shown_at_info.stdout).contains("Style/RedundantReturn"));

    fs::write(
        &config,
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n  Severity: refactor\n",
    )
    .unwrap();
    let refactor = run(&[
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        source.to_str().unwrap(),
    ]);
    assert_eq!(refactor.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refactor.stdout).contains(": R:"));
}

#[test]
fn autocorrect_fail_level_fails_even_after_successful_correction() {
    let temp = TempDir::new("autocorrect-fail-level");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );
    let source = temp.write("sample.rb", "def value\n  return 1\nend\n");
    let output = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Style/RedundantReturn",
        "--fail-level",
        "A",
        "-a",
        source.to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read_to_string(source).unwrap(), "def value\n  1\nend\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("[Corrected]"));
}

#[test]
fn excepted_external_cop_directive_is_removed_as_redundant() {
    let temp = TempDir::new("excepted-external-directive");
    let config = temp.write(
        ".rubocop.yml",
        "plugins: rubocop-rails\n\
         AllCops:\n  DisabledByDefault: true\n\
         Lint/RedundantCopDisableDirective:\n  Enabled: true\n\
         Rails/PluckId:\n  Enabled: true\n",
    );
    let source = temp.write(
        "sample.rb",
        "value = records.pluck(:id) # rubocop:disable Rails/PluckId\n",
    );

    let output = run(&[
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--except",
        "Rails/PluckId",
        "-A",
        source.to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(source).unwrap(),
        "value = records.pluck(:id)\n"
    );
}

#[test]
fn syntax_diagnostic_recovery_matches_rubocop_goldens() {
    let cases = [
        (
            "missing-end.rb",
            "def x\n  1\n",
            vec![
                (
                    "expected an `end` to close the `def` statement",
                    (1, 1, 1, 3),
                ),
                (
                    "unexpected end-of-input, assuming it is closing the parent top level context",
                    (2, 4, 3, 1),
                ),
            ],
        ),
        (
            "open-array.rb",
            "x = [1,\n",
            vec![
                ("expected an expression for the array element", (1, 7, 1, 7)),
                (
                    "unexpected end-of-input, assuming it is closing the parent top level context",
                    (1, 8, 2, 1),
                ),
            ],
        ),
        (
            "bad-close.rb",
            "foo]\n",
            vec![("unexpected ']', expecting end-of-input", (1, 4, 1, 4))],
        ),
        (
            "unterminated-string.rb",
            "x = \"abc\n",
            vec![("unterminated string meets end of file", (1, 9, 1, 8))],
        ),
    ];

    for (filename, source_text, expected) in cases {
        let temp = TempDir::new(filename);
        let config = temp.write(
            ".rubocop.yml",
            "AllCops:\n  NewCops: enable\n  TargetRubyVersion: 3.3\n",
        );
        let source = temp.write(filename, source_text);
        let output = run_json(&config, "Style/RedundantReturn", None, &[&source]);
        assert_eq!(output.status.code(), Some(1), "{filename}");

        let output_json = json(&output);
        let offenses = output_json["files"][0]["offenses"].as_sequence().unwrap();
        assert_eq!(offenses.len(), expected.len(), "{filename}");
        for (offense, (message, (start_line, start_column, last_line, last_column))) in
            offenses.iter().zip(expected)
        {
            assert_eq!(offense["cop_name"], "Lint/Syntax", "{filename}");
            assert_eq!(offense["severity"], "fatal", "{filename}");
            assert_eq!(
                offense["message"].as_str().unwrap().lines().next().unwrap(),
                message,
                "{filename}"
            );
            assert_eq!(offense["location"]["start_line"], start_line, "{filename}");
            assert_eq!(
                offense["location"]["start_column"], start_column,
                "{filename}"
            );
            assert_eq!(offense["location"]["last_line"], last_line, "{filename}");
            assert_eq!(
                offense["location"]["last_column"], last_column,
                "{filename}"
            );
        }
    }
}

#[test]
fn prism_semantic_context_diagnostics_do_not_become_syntax_offenses() {
    let temp = TempDir::new("template-yield");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\n  TargetRubyVersion: 3.2\n",
    );
    let source = temp.write("feed.builder", "xml.feed do\n  xml << yield\nend\n");

    let output = run_json(&config, "Lint/Syntax", None, &[&source]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        json(&output)["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn ruby_syntax_errors_are_fatal_offenses_not_tool_failures() {
    let temp = TempDir::new("syntax-error");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\n  TargetRubyVersion: 3.3\n",
    );
    let original = "def broken(\n";
    let source = temp.write("broken.rb", original);

    // RuboCop reports parser diagnostics regardless of the selected regular cop.
    let output = run_json(&config, "Style/RedundantReturn", Some("-A"), &[&source]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read_to_string(&source).unwrap(), original);

    let output_json = json(&output);
    let offenses = output_json["files"][0]["offenses"].as_sequence().unwrap();
    assert_eq!(offenses.len(), 2);
    assert_eq!(offenses[0]["cop_name"], "Lint/Syntax");
    assert_eq!(offenses[0]["severity"], "fatal");
    assert_eq!(
        offenses[0]["message"],
        "expected an `end` to close the `def` statement\n(Using Ruby 3.3 parser; configure using `TargetRubyVersion` parameter, under `AllCops`)"
    );
    assert_eq!(offenses[0]["location"]["start_line"], 1);
    assert_eq!(offenses[0]["location"]["start_column"], 1);
    assert_eq!(offenses[0]["location"]["last_column"], 3);
    assert_eq!(
        offenses[1]["message"],
        "unexpected end-of-input; expected a `)` to close the parameters\n(Using Ruby 3.3 parser; configure using `TargetRubyVersion` parameter, under `AllCops`)"
    );
    assert_eq!(offenses[1]["location"]["start_column"], 12);
    assert_eq!(offenses[1]["location"]["last_line"], 2);
    assert_eq!(offenses[1]["location"]["last_column"], 1);
}

#[test]
fn safe_and_unsafe_autocorrect_modes_match_rubocop_contract() {
    let temp = TempDir::new("autocorrect-modes");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\nLint/AssignmentInCondition:\n  AllowSafeAssignment: true\n",
    );
    let unsafe_safe = temp.write("unsafe-safe.rb", "if test = 10\nend\n");
    let unsafe_all = temp.write("unsafe-all.rb", "if test = 10\nend\n");

    let safe_output = run_json(
        &config,
        "Lint/AssignmentInCondition",
        Some("-a"),
        &[&unsafe_safe],
    );
    assert_eq!(safe_output.status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(&unsafe_safe).unwrap(),
        "if test = 10\nend\n"
    );
    let safe_json = json(&safe_output);
    assert_eq!(safe_json["files"][0]["offenses"][0]["corrected"], false);
    assert_eq!(safe_json["files"][0]["offenses"][0]["correctable"], true);

    let all_output = run_json(
        &config,
        "Lint/AssignmentInCondition",
        Some("-A"),
        &[&unsafe_all],
    );
    assert_eq!(all_output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&unsafe_all).unwrap(),
        "if (test = 10)\nend\n"
    );
    let all_json = json(&all_output);
    assert_eq!(all_json["files"][0]["offenses"][0]["corrected"], true);
    assert_eq!(all_json["summary"]["offense_count"], 1);
}

#[test]
fn safe_autocorrect_applies_safe_cops() {
    let temp = TempDir::new("safe-autocorrect");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let source = temp.write("safe.rb", "def answer\n  return 42\nend\n");

    let output = run_json(&config, "Style/RedundantReturn", Some("-a"), &[&source]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "def answer\n  42\nend\n"
    );
    let output_json = json(&output);
    assert_eq!(output_json["files"][0]["offenses"][0]["corrected"], true);
    assert_eq!(
        output_json["files"][0]["offenses"][0]["severity"],
        "convention"
    );
}

#[test]
fn corrected_offenses_do_not_hide_residual_exit_failure() {
    let temp = TempDir::new("corrected-with-residual");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\nStyle/RedundantReturn:\n  Enabled: true\nMetrics/MethodLength:\n  Enabled: true\n  Max: 1\n",
    );
    let source = temp.write("mixed.rb", "def answer\n  work\n  return 42\nend\n");

    let output = run_json(
        &config,
        "Style/RedundantReturn,Metrics/MethodLength",
        Some("-a"),
        &[&source],
    );

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "def answer\n  work\n  42\nend\n"
    );
    let output_json = json(&output);
    let offenses = output_json["files"][0]["offenses"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|offense| {
            (
                offense["cop_name"].as_str().unwrap(),
                offense["corrected"].as_bool().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        offenses,
        vec![
            ("Metrics/MethodLength", false),
            ("Style/RedundantReturn", true),
        ]
    );
}

#[test]
fn repeated_autocorrect_is_idempotent() {
    let temp = TempDir::new("idempotent-autocorrect");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let source = temp.write("idempotent.rb", "def answer\n  return 42\nend\n");

    let first = run_json(&config, "Style/RedundantReturn", Some("-A"), &[&source]);
    assert_eq!(first.status.code(), Some(0));
    let corrected = fs::read(&source).unwrap();

    let second = run_json(&config, "Style/RedundantReturn", Some("-A"), &[&source]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(fs::read(&source).unwrap(), corrected);
    assert!(
        json(&second)["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn incompatible_cops_follow_rubocop_correction_order() {
    let temp = TempDir::new("incompatible-autocorrect");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  NewCops: disable\nStyle/IfUnlessModifier:\n  Enabled: true\nStyle/SoleNestedConditional:\n  Enabled: true\n",
    );
    let source = temp.write(
        "incompatible.rb",
        "if foo\n  if bar\n    do_something\n  end\nend\n",
    );

    let output = run_json(
        &config,
        "Style/IfUnlessModifier,Style/SoleNestedConditional",
        Some("-A"),
        &[&source],
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(source).unwrap(),
        "do_something if foo && bar\n"
    );
}

#[test]
fn autocorrect_never_applies_inline_disabled_cops() {
    let temp = TempDir::new("disabled-autocorrect");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let original = "# rubocop:disable Style/RedundantReturn\ndef answer\n  return 42\nend\n";
    let source = temp.write("disabled.rb", original);

    let output = run_json(&config, "Style/RedundantReturn", Some("-A"), &[&source]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    let output_json = json(&output);
    assert!(
        output_json["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn legacy_cop_directives_do_not_suppress_after_the_upstream_rename() {
    let temp = TempDir::new("renamed-directive");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\nNaming/PredicateName:\n  ForbiddenPrefixes:\n    - has_\n",
    );
    let source = temp.write(
        "renamed.rb",
        "# rubocop: disable Naming/PredicateName\ndef has_value?\n  true\nend\n# rubocop: enable Naming/PredicateName\n",
    );

    let output = run_json(&config, "Naming/PredicatePrefix", None, &[&source]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        json(&output)["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn directive_scope_transitions_and_ignore_flag_match_rubocop() {
    let temp = TempDir::new("directive-scope-transitions");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n",
    );

    for (name, directives) in [
        (
            "all-then-cop",
            "# rubocop:disable all\n# rubocop:enable Style/RedundantReturn\n",
        ),
        (
            "department-then-cop",
            "# rubocop:disable Style\n# rubocop:enable Style/RedundantReturn\n",
        ),
        (
            "cop-then-department",
            "# rubocop:disable Style/RedundantReturn\n# rubocop:enable Style\n",
        ),
    ] {
        let source = temp.write(
            &format!("{name}.rb"),
            &format!("{directives}def value\n  return 1\nend\n"),
        );
        let output = run_json(&config, "Style/RedundantReturn", None, &[&source]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    let disabled = temp.write(
        "disabled.rb",
        "# rubocop:disable Style/RedundantReturn -- intentional\n\
         def value\n  return 1\nend\n",
    );
    let ordinary = run_json(&config, "Style/RedundantReturn", None, &[&disabled]);
    assert_eq!(ordinary.status.code(), Some(0));

    let ignored = run(&[
        "--no-warnings",
        "--format",
        "json",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Style/RedundantReturn",
        "--ignore-disable-comments",
        disabled.to_str().unwrap(),
    ]);
    assert_eq!(ignored.status.code(), Some(1));
    assert_eq!(
        json(&ignored)["files"][0]["offenses"][0]["cop_name"],
        "Style/RedundantReturn"
    );

    let inline = temp.write(
        "inline.rb",
        "def value\n  return 1 # rubocop:todo Style\nend\n",
    );
    assert_eq!(
        run_json(&config, "Style/RedundantReturn", None, &[&inline])
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn malformed_missing_and_redundant_directives_match_rubocop() {
    let temp = TempDir::new("directive-diagnostic-matrix");
    let syntax_config = temp.write(
        "syntax.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Lint/CopDirectiveSyntax:\n  Enabled: true\n",
    );
    let malformed = temp.write(
        "malformed.rb",
        "# rubocop:disable Style/RedundantReturn Style/IfUnlessModifier\n\
         def value\n  return 1\nend\n",
    );
    let malformed_output = run_json(
        &syntax_config,
        "Lint/CopDirectiveSyntax",
        None,
        &[&malformed],
    );
    assert_eq!(malformed_output.status.code(), Some(1));
    assert_eq!(
        json(&malformed_output)["files"][0]["offenses"][0]["message"],
        "Malformed directive comment detected. Cop names must be separated by commas. Comment in the directive must start with `--`."
    );

    let missing_config = temp.write(
        "missing.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Lint/MissingCopEnableDirective:\n  Enabled: true\n",
    );
    let missing = temp.write(
        "missing.rb",
        "# rubocop:disable Style/RedundantReturn\n\
         def value\n  1\nend\n",
    );
    let missing_output = run_json(
        &missing_config,
        "Lint/MissingCopEnableDirective",
        None,
        &[&missing],
    );
    assert_eq!(missing_output.status.code(), Some(1));
    assert!(
        json(&missing_output)["files"][0]["offenses"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Re-enable Style/RedundantReturn")
    );

    let redundant_config = temp.write(
        "redundant.yml",
        "AllCops:\n  DisabledByDefault: true\n\
         Style/RedundantReturn:\n  Enabled: true\n\
         Lint/RedundantCopDisableDirective:\n  Enabled: true\n",
    );
    let redundant = temp.write(
        "redundant.rb",
        "# rubocop:disable Style/RedundantReturn\n\
         def value\n  1\nend\n\
         # rubocop:enable Style/RedundantReturn\n",
    );
    let redundant_output = run(&[
        "--no-warnings",
        "--format",
        "json",
        "--config",
        redundant_config.to_str().unwrap(),
        redundant.to_str().unwrap(),
    ]);
    assert_eq!(redundant_output.status.code(), Some(1));
    assert_eq!(
        json(&redundant_output)["files"][0]["offenses"][0]["cop_name"],
        "Lint/RedundantCopDisableDirective"
    );
}

#[test]
fn json_formatter_includes_clean_files_and_rubocop_fields() {
    let temp = TempDir::new("json-schema");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let clean = temp.write("clean.rb", "def answer\n  42\nend\n");
    let offense = temp.write("offense.rb", "def answer\n  return 42\nend\n");

    let output = run_json(&config, "Style/RedundantReturn", None, &[&clean, &offense]);
    assert_eq!(output.status.code(), Some(1));
    let output_json = json(&output);

    assert_eq!(output_json["metadata"]["rubocop_version"], "1.85.0");
    assert_eq!(output_json["files"].as_sequence().unwrap().len(), 2);
    assert_eq!(
        output_json["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .len(),
        0
    );
    let reported = &output_json["files"][1]["offenses"][0];
    assert_eq!(reported["corrected"], false);
    assert_eq!(reported["correctable"], true);
    assert_eq!(reported["location"]["start_line"], 2);
    assert_eq!(reported["location"]["start_column"], 3);
    assert_eq!(reported["location"]["last_column"], 8);
    assert_eq!(reported["location"]["length"], 6);
    assert_eq!(reported["location"]["line"], 2);
    assert_eq!(reported["location"]["column"], 3);
    assert_eq!(output_json["summary"]["offense_count"], 1);
    assert_eq!(output_json["summary"]["target_file_count"], 2);
    assert_eq!(output_json["summary"]["inspected_file_count"], 2);
}

#[test]
fn emacs_formatter_uses_rubocop_columns_and_correctable_marker() {
    let temp = TempDir::new("emacs-schema");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let source = temp.write("offense.rb", "def answer\n  return 42\nend\n");
    let output = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .args(["--no-warnings", "--format", "emacs", "--config"])
        .arg(&config)
        .args(["--only", "Style/RedundantReturn"])
        .arg(&source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "{}:2:3: C: [Correctable] Style/RedundantReturn: Redundant `return` detected.\n",
            source.display()
        )
    );
}

#[test]
fn unicode_locations_use_rubocop_character_columns_and_lengths() {
    let temp = TempDir::new("unicode-locations");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  TargetRubyVersion: 3.3\n\
         Style/StringLiterals:\n  Enabled: true\n",
    );
    let source = temp.write(
        "unicode.rb",
        "x = \"😀\"; y = \"bad\"\nx = \"e\u{301}\"; y = \"bad\"\n",
    );

    let output = run_json(&config, "Style/StringLiterals", None, &[&source]);
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    let offenses = report["files"][0]["offenses"].as_sequence().unwrap();
    let locations: Vec<(u64, u64, u64, u64)> = offenses
        .iter()
        .map(|offense| {
            let location = &offense["location"];
            (
                location["start_line"].as_u64().unwrap(),
                location["start_column"].as_u64().unwrap(),
                location["last_column"].as_u64().unwrap(),
                location["length"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        locations,
        vec![(1, 5, 7, 3), (1, 14, 18, 5), (2, 5, 8, 4), (2, 15, 19, 5)]
    );

    let output = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .args(["--no-warnings", "--format", "emacs", "--config"])
        .arg(&config)
        .args(["--only", "Style/StringLiterals"])
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let emacs = String::from_utf8(output.stdout).unwrap();
    let prefixes: Vec<String> = emacs
        .lines()
        .map(|line| line.splitn(4, ':').take(3).collect::<Vec<_>>().join(":"))
        .collect();
    assert_eq!(
        prefixes,
        vec![
            format!("{}:1:5", source.display()),
            format!("{}:1:14", source.display()),
            format!("{}:2:5", source.display()),
            format!("{}:2:15", source.display()),
        ]
    );
}

#[test]
fn configless_cli_detects_target_ruby_version_from_gemspec() {
    let temp = TempDir::new("gemspec-target-ruby");
    temp.write(
        "example.gemspec",
        "Gem::Specification.new do |spec|\n  spec.required_ruby_version = \">= 3.2.0\"\nend\n",
    );
    let source = temp.write("modern.rb", "def value(key:)\n  { key: }\nend\n");
    let output = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .current_dir(&temp.path)
        .args(["--no-warnings", "--format", "json", "--only", "Lint/Syntax"])
        .arg(&source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    let output_json = json(&output);
    assert!(
        output_json["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn target_ruby_environment_override_takes_precedence_over_config() {
    let temp = TempDir::new("target-ruby-env");
    let config = temp.write(".rubocop.yml", "AllCops:\n  TargetRubyVersion: 3.2\n");
    let source = temp.write("modern.rb", "value = { key: }\n");
    let output = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .env("RUBOCOP_TARGET_RUBY_VERSION", "3.0")
        .args(["--no-warnings", "--format", "json", "--config"])
        .arg(&config)
        .args(["--only", "Lint/Syntax"])
        .arg(&source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let output_json = json(&output);
    assert_eq!(
        output_json["files"][0]["offenses"][0]["cop_name"].as_str(),
        Some("Lint/Syntax")
    );
    assert!(
        output_json["files"][0]["offenses"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Using Ruby 3.0 parser")
    );
}

#[test]
fn target_ruby_syntax_matrix_enforces_language_boundaries() {
    let temp = TempDir::new("target-ruby-syntax-matrix");
    let run_syntax = |version: &str, source: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
            .current_dir(&temp.path)
            .env("RUBOCOP_TARGET_RUBY_VERSION", version)
            .env_remove("RUBOCOP_OPTS")
            .args([
                "--no-warnings",
                "--format",
                "json",
                "--only",
                "Lint/Syntax",
                "--stdin",
                "case.rb",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    let boundaries = [
        (
            "required keyword argument",
            "2.0",
            "2.1",
            "def f(x:); x; end",
        ),
        ("rational literal", "2.0", "2.1", "1r"),
        ("imaginary literal", "2.0", "2.1", "1i"),
        ("quoted hash label", "2.1", "2.2", "{\"a\": 1}"),
        ("safe navigation", "2.2", "2.3", "x&.foo"),
        ("squiggly heredoc", "2.2", "2.3", "<<~RUBY\n  x\nRUBY\n"),
        ("rescue in do block", "2.4", "2.5", "proc do\nrescue\nend"),
        ("rescue in lambda do", "2.5", "2.6", "-> do rescue; end"),
        ("endless range", "2.5", "2.6", "1.."),
        ("beginless range", "2.6", "2.7", "..1"),
        (
            "argument forwarding",
            "2.6",
            "2.7",
            "def f(...); g(...); end",
        ),
        ("pattern matching", "2.6", "2.7", "case x; in Integer; end"),
        ("endless method", "2.7", "3.0", "def f = 1"),
        ("rightward assignment", "2.7", "3.0", "x => y"),
        ("find pattern", "2.7", "3.0", "case x; in [*, a, *]; end"),
        ("hash value omission", "3.0", "3.1", "x = 1; { x: }"),
        (
            "anonymous block forwarding",
            "3.0",
            "3.1",
            "def f(&); g(&); end",
        ),
        ("pin expression", "3.0", "3.1", "case x; in ^(1 + 1); end"),
        (
            "anonymous rest forwarding",
            "3.1",
            "3.2",
            "def f(*); g(*); end",
        ),
        (
            "anonymous keyword-rest forwarding",
            "3.1",
            "3.2",
            "def f(**); g(**); end",
        ),
        (
            "leading-line logical continuation",
            "3.4",
            "4.0",
            "true\n&& false",
        ),
        (
            "command call in a composed endless method",
            "3.4",
            "4.0",
            "private def f = puts \"x\"",
        ),
    ];

    for (name, before, since, source) in boundaries {
        let rejected = run_syntax(before, source);
        assert_eq!(
            rejected.status.code(),
            Some(1),
            "{name} must be rejected under Ruby {before}: {}",
            String::from_utf8_lossy(&rejected.stdout)
        );
        let rejected_json = json(&rejected);
        assert_eq!(
            rejected_json["files"][0]["offenses"][0]["cop_name"].as_str(),
            Some("Lint/Syntax"),
            "{name} under Ruby {before}"
        );

        let accepted = run_syntax(since, source);
        assert_eq!(
            accepted.status.code(),
            Some(0),
            "{name} must be accepted under Ruby {since}: {}",
            String::from_utf8_lossy(&accepted.stdout)
        );
    }

    for source in ["true\n|| false", "true\nand false", "true\nor false"] {
        assert_eq!(
            run_syntax("3.4", source).status.code(),
            Some(1),
            "{source:?} must be rejected under Ruby 3.4"
        );
        assert_eq!(
            run_syntax("4.0", source).status.code(),
            Some(0),
            "{source:?} must be accepted under Ruby 4.0"
        );
    }

    for version in [
        "2.0", "2.1", "2.2", "2.3", "2.4", "2.5", "2.6", "2.7", "3.0", "3.1", "3.2", "3.3", "3.4",
        "4.0", "4.1",
    ] {
        let output = run_syntax(version, "puts :ok");
        assert_eq!(
            output.status.code(),
            Some(0),
            "baseline syntax under Ruby {version}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    // Prism reports this semantic diagnostic under its latest grammar, while
    // RuboCop's ProcessedSource does not expose it as Lint/Syntax.
    for version in ["2.0", "2.5", "3.4", "4.1"] {
        let output = run_syntax(version, "class A; return; end");
        assert_eq!(
            output.status.code(),
            Some(0),
            "class-body return under Ruby {version}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn unsupported_target_ruby_version_is_a_cli_error() {
    let temp = TempDir::new("unsupported-target-ruby");
    let config = temp.write(".rubocop.yml", "AllCops:\n  TargetRubyVersion: 9.9\n");
    let source = temp.write("example.rb", "puts :ok\n");
    let output = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .env_remove("RUBOCOP_TARGET_RUBY_VERSION")
        .args(["--config"])
        .arg(&config)
        .arg(&source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("RuboCop found unknown Ruby version 9.9"));
    assert!(stderr.contains("Supported versions: 2.0, 2.1"));
}

#[cfg(unix)]
#[test]
fn autocorrect_atomically_preserves_symlink_permissions_and_line_endings() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = TempDir::new("atomic-correction");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let target = temp.write("target.rb", "def answer\r\n  return 42\r\nend\r\n");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o744)).unwrap();
    let link = temp.path.join("linked.rb");
    symlink(&target, &link).unwrap();

    let output = run_json(&config, "Style/RedundantReturn", Some("-a"), &[&link]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "def answer\r\n  42\r\nend\r\n"
    );
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o744
    );
    assert!(fs::read_dir(&temp.path).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".tmp")
    }));
}

#[test]
fn non_utf8_source_boundaries_match_rubocop_and_preserve_encoding() {
    let temp = TempDir::new("non-utf8-source");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\n  TargetRubyVersion: 3.2\n",
    );

    let invalid = temp.write_bytes("invalid.rb", b"value = \"\xff\"\n");
    let output = run_json(&config, "Lint/Syntax", None, &[&invalid]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let report = json(&output);
    assert_eq!(report["summary"]["target_file_count"], 1);
    assert_eq!(report["summary"]["inspected_file_count"], 1);
    assert_eq!(report["files"][0]["offenses"][0]["severity"], "fatal");
    assert_eq!(
        report["files"][0]["offenses"][0]["message"],
        "Invalid byte sequence in utf-8."
    );
    assert_eq!(report["files"][0]["offenses"][0]["location"]["line"], 1);
    assert_eq!(report["files"][0]["offenses"][0]["location"]["column"], 1);
    assert_eq!(report["files"][0]["offenses"][0]["location"]["length"], 0);

    let unknown = temp.write_bytes("unknown.rb", b"# encoding: definitely-nope\nvalue = 1\n");
    let output = run_json(&config, "Lint/Syntax", None, &[&unknown]);
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(
        report["files"][0]["offenses"][0]["message"],
        "Unknown encoding name - definitely-nope."
    );
    assert_eq!(report["files"][0]["offenses"][0]["location"]["column"], 1);
    assert_eq!(report["files"][0]["offenses"][0]["location"]["length"], 0);

    let binary = temp.write_bytes("binary.rb", b"# encoding: ASCII-8BIT\nvalue = \"\xff\"\n");
    let output = run_json(&config, "Style/StringLiterals", None, &[&binary]);
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(
        report["files"][0]["offenses"][0]["cop_name"],
        "Style/StringLiterals"
    );
    assert_eq!(
        report["files"][0]["offenses"][0]["location"]["start_line"],
        2
    );
    assert_eq!(
        report["files"][0]["offenses"][0]["location"]["start_column"],
        9
    );
    assert_eq!(report["files"][0]["offenses"][0]["location"]["length"], 3);

    let output = run_json(&config, "Style/StringLiterals", Some("-a"), &[&binary]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read(&binary).unwrap(),
        b"# encoding: ASCII-8BIT\nvalue = '\xff'\n"
    );

    let windows_31j = temp.write_bytes(
        "windows-31j.rb",
        b"# encoding: Windows-31J\nvalue = \"\x82\xa0\"\n",
    );
    let output = run_json(&config, "Style/StringLiterals", Some("-a"), &[&windows_31j]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["files"][0]["offenses"][0]["location"]["length"], 3);
    assert_eq!(
        fs::read(&windows_31j).unwrap(),
        b"# encoding: Windows-31J\nvalue = '\x82\xa0'\n"
    );
}

#[test]
fn non_utf8_stdin_is_checked_and_corrected_without_transcoding() {
    let temp = TempDir::new("non-utf8-stdin");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  DisabledByDefault: true\n  TargetRubyVersion: 3.3\n\
         Style/StringLiterals:\n  Enabled: true\n",
    );
    let virtual_path = temp.path.join("virtual.rb");
    let args = [
        "--no-warnings",
        "--config",
        config.to_str().unwrap(),
        "--only",
        "Style/StringLiterals",
        "--autocorrect",
        "--stdin",
        virtual_path.to_str().unwrap(),
    ];
    let separator = b"====================\n";

    for (source, corrected) in [
        (
            b"# encoding: ASCII-8BIT\nvalue = \"\xff\"\n".as_slice(),
            b"# encoding: ASCII-8BIT\nvalue = '\xff'\n".as_slice(),
        ),
        (
            b"# encoding: Windows-31J\nvalue = \"\x82\xa0\"\n".as_slice(),
            b"# encoding: Windows-31J\nvalue = '\x82\xa0'\n".as_slice(),
        ),
        (
            b"# encoding: Big5\nvalue = \"\xa4\xa4\"\n".as_slice(),
            b"# encoding: Big5\nvalue = '\xa4\xa4'\n".as_slice(),
        ),
        (
            b"# encoding: ISO-8859-1\nvalue = \"\x80\"\n".as_slice(),
            b"# encoding: ISO-8859-1\nvalue = '\x80'\n".as_slice(),
        ),
        (
            b"# encoding: CP949\nvalue = \"\xc7\xd1\"\n".as_slice(),
            b"# encoding: CP949\nvalue = '\xc7\xd1'\n".as_slice(),
        ),
        (
            b"# encoding: macRoman\nvalue = \"\x8e\"\n".as_slice(),
            b"# encoding: macRoman\nvalue = '\x8e'\n".as_slice(),
        ),
    ] {
        let output = run_stdin_bytes(&args, source);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty());
        let split = output
            .stdout
            .windows(separator.len())
            .position(|window| window == separator)
            .expect("corrected stdin separator");
        assert!(
            String::from_utf8_lossy(&output.stdout[..split])
                .contains("[Corrected] Style/StringLiterals")
        );
        assert_eq!(&output.stdout[split + separator.len()..], corrected);
    }

    let invalid = b"value = \"\xff\"\n";
    let invalid_output = run_stdin_bytes(
        &[
            "--no-warnings",
            "--format",
            "json",
            "--config",
            config.to_str().unwrap(),
            "--only",
            "Style/StringLiterals",
            "--stdin",
            virtual_path.to_str().unwrap(),
        ],
        invalid,
    );
    assert_eq!(invalid_output.status.code(), Some(1));
    assert!(invalid_output.stderr.is_empty());
    let report = json(&invalid_output);
    assert_eq!(
        report["files"][0]["offenses"][0]["message"],
        "Invalid byte sequence in utf-8."
    );
    assert_eq!(report["files"][0]["offenses"][0]["cop_name"], "Lint/Syntax");

    let invalid_correction = run_stdin_bytes(&args, invalid);
    assert_eq!(invalid_correction.status.code(), Some(1));
    let split = invalid_correction
        .stdout
        .windows(separator.len())
        .position(|window| window == separator)
        .expect("uncorrected stdin separator");
    assert_eq!(
        &invalid_correction.stdout[split + separator.len()..],
        invalid
    );
}

#[test]
fn source_shape_matrix_preserves_exact_bytes_through_correction() {
    let temp = TempDir::new("source-shape-matrix");
    let config = temp.write(
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\n  TargetRubyVersion: 3.2\n",
    );
    let cases: &[(&str, &[u8], &[u8], u64)] = &[
        (
            "bom.rb",
            b"\xef\xbb\xbfdef value\n  return 1\nend\n",
            b"\xef\xbb\xbfdef value\n  1\nend\n",
            2,
        ),
        (
            "crlf.rb",
            b"def value\r\n  return 1\r\nend\r\n",
            b"def value\r\n  1\r\nend\r\n",
            2,
        ),
        (
            "no-final-newline.rb",
            b"def value\n  return 1\nend",
            b"def value\n  1\nend",
            2,
        ),
        (
            "tabs.rb",
            b"def value\n\treturn 1\nend\n",
            b"def value\n\t1\nend\n",
            2,
        ),
        (
            "heredoc.rb",
            b"def value\n  return <<~TEXT\n    hello\n  TEXT\nend\n",
            b"def value\n  <<~TEXT\n    hello\n  TEXT\nend\n",
            2,
        ),
        (
            "embedded-doc.rb",
            b"=begin\nnotes\n=end\ndef value\n  return 1\nend\n",
            b"=begin\nnotes\n=end\ndef value\n  1\nend\n",
            5,
        ),
    ];

    for (name, before, after, line) in cases {
        let source = temp.write_bytes(name, before);
        let output = run_json(&config, "Style/RedundantReturn", Some("-a"), &[&source]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = json(&output);
        assert_eq!(
            report["files"][0]["offenses"][0]["location"]["start_line"],
            *line
        );
        assert_eq!(fs::read(&source).unwrap(), *after, "{name}");
    }

    let mut large = vec![b'#'];
    large.extend(std::iter::repeat_n(b'x', 2 * 1024 * 1024));
    large.extend_from_slice(b"\ndef value\n  return 1\nend\n");
    let large_path = temp.write_bytes("generated.rb", &large);
    let output = run_json(&config, "Style/RedundantReturn", Some("-a"), &[&large_path]);
    assert_eq!(output.status.code(), Some(0));
    let corrected = fs::read(&large_path).unwrap();
    assert_eq!(corrected.len(), large.len() - "return ".len());
    assert!(corrected.ends_with(b"\ndef value\n  1\nend\n"));
}

#[cfg(unix)]
#[test]
fn script_permission_autocorrect_matches_rubocop_filesystem_action() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("script-permission-correction");
    let config = temp.write(".rubocop.yml", "AllCops:\n  NewCops: enable\n");
    let source = temp.write("script.rb", "#!/usr/bin/env ruby\nputs 'ok'\n");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o644)).unwrap();

    let output = run_json(&config, "Lint/ScriptPermission", Some("-a"), &[&source]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::metadata(&source).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert!(
        json(&output)["files"][0]["offenses"]
            .as_sequence()
            .unwrap()
            .is_empty()
    );
}
