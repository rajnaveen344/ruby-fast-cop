use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ruby-fast-cop-{name}-{}-{nonce}",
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
        fs::remove_dir_all(&self.path).unwrap();
    }
}

fn validator() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/validate_parity_json.rb")
}

fn validate(input: &Path, output: &Path) -> std::process::Output {
    Command::new("ruby")
        .arg(validator())
        .arg(input)
        .arg(output)
        .output()
        .unwrap()
}

#[test]
fn parity_json_validator_accepts_strict_records_and_empty_offense_sets() {
    let temp = TempDir::new("valid-parity-json");
    let input = temp.write(
        "valid.json",
        r#"{
          "files": [
            {"path":"lib/clean.rb","offenses":[]},
            {"path":"lib/bad.rb","offenses":[{
              "severity":"info",
              "message":"Use a guard clause.\nSecond line.",
              "cop_name":"Style/GuardClause",
              "corrected":false,
              "correctable":true,
              "location":{"line":2,"column":3,"length":6}
            }]}
          ],
          "summary":{"offense_count":1,"target_file_count":2,"inspected_file_count":2}
        }"#,
    );
    let emacs = temp.path.join("records.txt");
    let result = validate(&input, &emacs);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(emacs).unwrap(),
        "lib/bad.rb:2:3: I: [Correctable] Style/GuardClause: Use a guard clause.\\nSecond line.\n"
    );

    let empty = temp.write(
        "empty.json",
        r#"{
          "files":[{"path":"lib/clean.rb","offenses":[]}],
          "summary":{"offense_count":0,"target_file_count":1,"inspected_file_count":1}
        }"#,
    );
    let result = validate(&empty, &temp.path.join("empty.txt"));
    assert!(result.status.success());
}

#[test]
fn parity_json_validator_rejects_zero_files_and_malformed_records() {
    let temp = TempDir::new("invalid-parity-json");
    let cases = [
        (
            "zero.json",
            r#"{"files":[],"summary":{"offense_count":0,"target_file_count":0,"inspected_file_count":0}}"#,
            "summary.target_file_count must be an integer >= 1",
        ),
        ("truncated.json", r#"{"files":["#, "invalid parity JSON"),
        (
            "bad-record.json",
            r#"{
              "files":[{"path":"lib/a.rb","offenses":[{
                "severity":"notice","message":"bad","cop_name":"not-a-cop",
                "correctable":false,"location":{"line":1,"column":1,"length":1}
              }]}],
              "summary":{"offense_count":1,"target_file_count":1,"inspected_file_count":1}
            }"#,
            "severity is unknown",
        ),
        (
            "wrong-count.json",
            r#"{
              "files":[{"path":"lib/a.rb","offenses":[]}],
              "summary":{"offense_count":1,"target_file_count":1,"inspected_file_count":1}
            }"#,
            "summary.offense_count 1 != offense records 0",
        ),
    ];

    for (name, contents, expected) in cases {
        let input = temp.write(name, contents);
        let result = validate(&input, &temp.path.join(format!("{name}.txt")));
        assert_eq!(result.status.code(), Some(2), "{name}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{name}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
