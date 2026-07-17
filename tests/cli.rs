use serde_yaml::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"))
        .args(args)
        .output()
        .unwrap()
}

fn run_json(config: &Path, cop: &str, mode: Option<&str>, paths: &[&Path]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ruby-fast-cop"));
    command
        .args(["--no-warnings", "--format", "json", "--config"])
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
    let unreadable = run(&[
        "--config",
        valid_config.to_str().unwrap(),
        "-A",
        invalid_source.to_str().unwrap(),
    ]);
    assert_eq!(unreadable.status.code(), Some(2));
    assert_eq!(fs::read(&invalid_source).unwrap(), original);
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
