use ruby_fast_cop::{
    build_cops_from_config_filtered, check_and_correct_file_with_cops,
    check_file_with_config_and_cops, find_unsupported_cops, registered_cop_names, Config, Offense,
};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Emacs,
    Json,
}

impl OutputFormat {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "emacs" | "simple" | "clang" => Some(Self::Emacs),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

#[derive(Default)]
struct RunStats {
    total_offenses: usize,
    total_corrected: usize,
    files_inspected: usize,
    offenses: Vec<Offense>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Parse arguments
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut config_path: Option<PathBuf> = None;
    let mut show_warnings = true;
    let mut autocorrect = false;
    let mut format = OutputFormat::Emacs;
    let mut only: Option<Vec<String>> = None;
    let mut except: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-c" | "--config" => {
                if i + 1 < args.len() {
                    config_path = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("Error: --config requires a path argument");
                    std::process::exit(1);
                }
            }
            "-f" | "--format" => {
                if i + 1 < args.len() {
                    format = match OutputFormat::parse(&args[i + 1]) {
                        Some(format) => format,
                        None => {
                            eprintln!("Unknown formatter: {}", args[i + 1]);
                            std::process::exit(1);
                        }
                    };
                    i += 2;
                } else {
                    eprintln!("Error: --format requires a formatter argument");
                    std::process::exit(1);
                }
            }
            "--only" => {
                if i + 1 < args.len() {
                    only = Some(parse_cop_list(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("Error: --only requires a cop list");
                    std::process::exit(1);
                }
            }
            "--except" => {
                if i + 1 < args.len() {
                    except.extend(parse_cop_list(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("Error: --except requires a cop list");
                    std::process::exit(1);
                }
            }
            "-a" | "--autocorrect" | "--auto-correct" => {
                autocorrect = true;
                i += 1;
            }
            "-A" | "--autocorrect-all" | "--auto-correct-all" => {
                autocorrect = true;
                i += 1;
            }
            "--no-warnings" => {
                show_warnings = false;
                i += 1;
            }
            "--list-cops" => {
                for name in registered_cop_names() {
                    println!("{}", name);
                }
                return;
            }
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-v" | "--version" => {
                println!("ruby-fast-cop {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            arg if arg.starts_with('-') => {
                eprintln!("Unknown option: {}", arg);
                std::process::exit(1);
            }
            _ => {
                paths.push(PathBuf::from(&args[i]));
                i += 1;
            }
        }
    }

    if only.is_some() && !except.is_empty() {
        eprintln!("Error: --only and --except cannot be combined");
        std::process::exit(1);
    }

    // Default path if none specified
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }

    // Load configuration
    let config = if let Some(ref path) = config_path {
        match Config::load_from_file(path) {
            Ok(cfg) => cfg,
            Err(e) => {
                eprintln!("Error loading config: {}", e);
                std::process::exit(1);
            }
        }
    } else {
        // Try to find .rubocop.yml in current directory or parent directories
        match find_config_file() {
            Some(path) => match Config::load_from_file(&path) {
                Ok(cfg) => cfg,
                Err(e) => {
                    eprintln!("Error loading config: {}", e);
                    std::process::exit(1);
                }
            },
            None => Config::default(),
        }
    };

    // Check for unsupported cops and warn
    if show_warnings {
        let unsupported = find_unsupported_cops(&config);
        if !unsupported.is_empty() {
            eprintln!("Warning: The following cops are not yet supported by ruby-fast-cop:");
            for cop in &unsupported {
                eprintln!("  - {}", cop);
            }
            eprintln!();
        }
    }

    let cops = build_cops_from_config_filtered(&config, only.as_deref(), &except);
    let mut stats = RunStats::default();

    for path in paths {
        if path.is_file() && config.should_inspect_file(&path) {
            process_file(&path, &config, &cops, autocorrect, &mut stats);
        } else if path.is_dir() {
            // Walk directory for .rb files
            for entry in walkdir(&path) {
                if config.should_inspect_file(&entry) {
                    process_file(&entry, &config, &cops, autocorrect, &mut stats);
                }
            }
        }
    }

    print_results(format, autocorrect, &stats);

    if stats.total_offenses > 0 {
        std::process::exit(1);
    }
}

fn process_file(
    path: &PathBuf,
    config: &Config,
    cops: &[Box<dyn ruby_fast_cop::cops::Cop>],
    autocorrect: bool,
    stats: &mut RunStats,
) {
    // Skip if globally excluded
    if config.is_excluded(path) {
        return;
    }

    if autocorrect {
        match check_and_correct_file_with_cops(path, config, cops, true) {
            Ok((offenses, corrected)) => {
                stats.files_inspected += 1;
                stats.total_offenses += offenses.len();
                stats.total_corrected += corrected;
                stats.offenses.extend(offenses);
            }
            Err(e) => {
                eprintln!("Error processing {}: {}", path.display(), e);
            }
        }
    } else {
        match check_file_with_config_and_cops(path, config, cops) {
            Ok(offenses) => {
                stats.files_inspected += 1;
                stats.total_offenses += offenses.len();
                stats.offenses.extend(offenses);
            }
            Err(e) => {
                eprintln!("Error reading {}: {}", path.display(), e);
            }
        }
    }
}

fn parse_cop_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn print_results(format: OutputFormat, autocorrect: bool, stats: &RunStats) {
    match format {
        OutputFormat::Emacs => {
            for offense in &stats.offenses {
                let marker = if autocorrect && offense.correction.is_some() {
                    "[Corrected] "
                } else {
                    ""
                };
                println!("{}{}", marker, offense);
            }
            println!();
            if autocorrect && stats.total_corrected > 0 {
                println!(
                    "{} files inspected, {} offenses detected, {} offenses corrected",
                    stats.files_inspected, stats.total_offenses, stats.total_corrected
                );
            } else {
                println!(
                    "{} files inspected, {} offenses detected",
                    stats.files_inspected, stats.total_offenses
                );
            }
        }
        OutputFormat::Json => print_json_results(autocorrect, stats),
    }
}

fn print_json_results(autocorrect: bool, stats: &RunStats) {
    print!(
        "{{\"metadata\":{{\"files_inspected\":{},\"offense_count\":{},\"corrected_count\":{}}},\"files\":[",
        stats.files_inspected, stats.total_offenses, stats.total_corrected
    );
    let mut first_file = true;
    let mut idx = 0;
    while idx < stats.offenses.len() {
        let filename = &stats.offenses[idx].filename;
        if !first_file {
            print!(",");
        }
        first_file = false;
        print!("{{\"path\":\"{}\",\"offenses\":[", json_escape(filename));
        let mut first_offense = true;
        while idx < stats.offenses.len() && stats.offenses[idx].filename == *filename {
            let offense = &stats.offenses[idx];
            if !first_offense {
                print!(",");
            }
            first_offense = false;
            print!(
                "{{\"severity\":\"{}\",\"message\":\"{}\",\"cop_name\":\"{}\",\"corrected\":{},\"location\":{{\"start_line\":{},\"start_column\":{},\"last_line\":{},\"last_column\":{}}}}}",
                offense.severity,
                json_escape(&offense.message),
                json_escape(&offense.cop_name),
                autocorrect && offense.correction.is_some(),
                offense.location.line,
                offense.location.column + 1,
                offense.location.last_line,
                offense.location.last_column + 1
            );
            idx += 1;
        }
        print!("]}}");
    }
    println!("]}}");
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn find_config_file() -> Option<PathBuf> {
    let mut current = std::env::current_dir().ok()?;

    loop {
        let config_path = current.join(".rubocop.yml");
        if config_path.exists() {
            return Some(config_path);
        }

        if !current.pop() {
            break;
        }
    }

    None
}

fn print_help() {
    println!(
        r#"ruby-fast-cop - A fast Ruby linter written in Rust

USAGE:
    ruby-fast-cop [OPTIONS] [FILES/DIRS...]

OPTIONS:
    -a, --autocorrect          Autocorrect offenses (safe corrections only)
    -A, --autocorrect-all      Autocorrect offenses (safe and unsafe)
    -c, --config <PATH>        Use specified config file instead of .rubocop.yml
    -f, --format <FORMAT>      Output format: emacs, json
    --only <COPS>              Run only comma-separated cops/departments
    --except <COPS>            Exclude comma-separated cops/departments
    --list-cops                Print implemented cop names and exit
    --no-warnings              Don't show warnings about unsupported cops
    -h, --help                 Show this help message
    -v, --version              Show version

EXAMPLES:
    ruby-fast-cop                    Check all .rb files in current directory
    ruby-fast-cop -a .               Autocorrect all .rb files in current directory
    ruby-fast-cop app lib            Check .rb files in app/ and lib/ directories
    ruby-fast-cop foo.rb bar.rb      Check specific files
    ruby-fast-cop -c custom.yml .    Use custom config file

CONFIGURATION:
    ruby-fast-cop reads .rubocop.yml from the current directory or parent
    directories. It supports:

    - inherit_from (for local files, e.g., inherit_from: .rubocop-base.yml)
    - inherit_gem (for gems, uses Ruby's gem system to locate gems)
    - AllCops/Exclude patterns
    - Per-cop Enabled/Exclude settings
    - EnforcedStyle for style cops
    - Max for metrics cops

    Gem resolution uses Ruby's Gem::Specification (requires ruby in PATH).

SUPPORTED COPS:
    Layout/LineLength
    Lint/AssignmentInCondition
    Lint/Debugger
    Metrics/BlockLength
    Style/AutoResourceCleanup
    Style/FormatStringToken
    Style/HashSyntax
    Style/MethodCalledOnDoEndBlock
    Style/RaiseArgs
    Style/RescueStandardError
    Style/StringMethods

Unsupported cops in your config will be listed as warnings.
"#
    );
}

/// Simple recursive directory walker
fn walkdir(path: &std::path::Path) -> Vec<PathBuf> {
    let mut files = Vec::new();

    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // Skip hidden directories and common exclude patterns
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with('.') || name == "node_modules" || name == "vendor" {
                        continue;
                    }
                }
                files.extend(walkdir(&path));
            } else {
                files.push(path);
            }
        }
    }

    files
}
