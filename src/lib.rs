// ── Crate-wide macros (must appear before `mod` declarations) ──

/// Extract a Prism node's name as a `Cow<str>`.
/// Shorthand for `String::from_utf8_lossy(node.name().as_slice())`.
#[macro_export]
macro_rules! node_name {
    ($node:expr) => {
        String::from_utf8_lossy($node.name().as_slice())
    };
}

// ── Modules ──

pub mod ast;
pub mod config;
pub mod cop_defaults;
pub mod cops;
pub mod correction;
mod correction_metadata;
pub mod corrector;
mod disable_uncorrectable;
pub mod helpers;
pub mod offense;
mod source_file;

pub use config::Config;
pub use correction::{
    CorrectionError, CorrectionResult, apply_corrections, apply_corrections_detailed,
    try_apply_corrections_detailed, try_apply_corrections_detailed_for_version,
};
pub use offense::{Correction, Edit, Location, Offense, Severity};

use ruby_prism::parse;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum Error {
    #[error("Failed to read file: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid correction: {0}")]
    Correction(#[from] CorrectionError),
    #[error("Infinite correction loop detected in {filename}; caused by {cop_names}")]
    InfiniteCorrectionLoop { filename: String, cop_names: String },
    #[error(
        "Infinite correction loop detected in {filename}: exceeded {iterations} iterations; caused by {cop_names}"
    )]
    CorrectionIterationLimit {
        filename: String,
        iterations: usize,
        cop_names: String,
    },
    #[error("Autocorrection introduced invalid Ruby syntax in {filename}: {message}")]
    IntroducedSyntaxError { filename: String, message: String },
    #[error("Corrected source cannot be represented in its original {encoding} encoding")]
    SourceEncoding { encoding: String },
}

pub type Result<T> = std::result::Result<T, Error>;

/// Check Ruby source code for offenses using all cops with default config
pub fn check_source(source: &str, filename: &str) -> Vec<Offense> {
    let all_cops = cops::all();
    check_source_with_cops(source, filename, &all_cops)
}

/// Check Ruby source code for offenses using specific cops
pub fn check_source_with_cops(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
) -> Vec<Offense> {
    let parser_source = source_file::parser_source(source);
    let result = parse(parser_source.as_bytes());
    cops::run_cops(cops, &result, source, filename)
}

/// Check a file for offenses using default cops
pub fn check_file(path: &Path) -> Result<Vec<Offense>> {
    let source_file = source_file::SourceFile::read(path)?;
    let filename = path.to_string_lossy();
    if let Some(message) = source_file.syntax_error.as_ref() {
        return Ok(vec![cops::lint::source_encoding_offense(
            &filename,
            message.clone(),
        )]);
    }
    let mut offenses = check_source(&source_file.text, &filename);
    source_file.map_offense_offsets(&mut offenses);
    Ok(offenses)
}

/// Check a file for offenses using configuration
pub fn check_file_with_config(path: &Path, config: &Config) -> Result<Vec<Offense>> {
    let cops = build_cops_from_config(config);
    check_file_with_config_and_cops(path, config, &cops)
}

/// Check a file for offenses using configuration and an already-selected cop set.
pub fn check_file_with_config_and_cops(
    path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
) -> Result<Vec<Offense>> {
    // Check if file is globally excluded
    if config.is_excluded(path) {
        return Ok(vec![]);
    }

    let source_file = source_file::SourceFile::read(path)?;
    let filename = path.to_string_lossy();
    if let Some(message) = source_file.syntax_error.as_ref() {
        return Ok(vec![cops::lint::source_encoding_offense(
            &filename,
            message.clone(),
        )]);
    }
    let source = &source_file.text;

    let parser_source = source_file::parser_source(source);
    let result = parse(parser_source.as_bytes());
    let target_ruby_version = config.all_cops.target_ruby_version.unwrap_or(2.7);
    let mut offenses = run_cops_for_file(
        config,
        cops,
        &result,
        source,
        &filename,
        target_ruby_version,
        Some(path),
        Some(path),
    );
    source_file.map_offense_offsets(&mut offenses);

    Ok(offenses)
}

/// Maximum number of correction iterations before giving up.
/// Matches RuboCop's `Runner::MAX_ITERATIONS = 200`. The tester relies on
/// this cap matching RuboCop so that `expect_correction(loop: true)` semantics
/// converge identically.
const MAX_CORRECTION_ITERATIONS: usize = 200;
static NEXT_CORRECTION_TEMP_FILE: AtomicUsize = AtomicUsize::new(0);

/// Correction policy matching RuboCop's CLI modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutocorrectMode {
    /// Lint without modifying source.
    None,
    /// Apply only cops whose effective `SafeAutoCorrect` is true (`-a`).
    Safe,
    /// Apply every available correction (`-A`).
    All,
}

/// Full correction policy used by CLI and editor integrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutocorrectOptions {
    pub mode: AutocorrectMode,
    pub disable_uncorrectable: bool,
    pub editor_mode: bool,
}

impl AutocorrectOptions {
    pub const fn new(mode: AutocorrectMode) -> Self {
        Self {
            mode,
            disable_uncorrectable: false,
            editor_mode: false,
        }
    }
}

/// Offense as presented by autocorrect-aware formatters.
#[derive(Debug, Clone)]
pub struct ReportedOffense {
    pub offense: Offense,
    pub corrected: bool,
    pub corrected_with_todo: bool,
}

/// Detailed result needed by RuboCop-compatible CLI formatters and exit logic.
#[derive(Debug)]
pub struct FileCorrectionReport {
    /// Corrected and residual offenses, preserving their original locations.
    pub reported_offenses: Vec<ReportedOffense>,
    /// Offenses still present after correction; these determine exit status.
    pub remaining_offenses: Vec<Offense>,
    /// Number of text edits applied across all correction passes.
    pub total_applied: usize,
}

/// Detailed result for source supplied through stdin or an editor integration.
#[derive(Debug)]
pub struct SourceCorrectionReport {
    /// Source after all allowed correction passes.
    pub corrected_source: String,
    /// Corrected and residual offenses, preserving their original locations.
    pub reported_offenses: Vec<ReportedOffense>,
    /// Offenses still present after correction; these determine exit status.
    pub remaining_offenses: Vec<Offense>,
    /// Number of text edits applied across all correction passes.
    pub total_applied: usize,
}

/// Detailed result for byte-oriented stdin or editor integrations.
///
/// Unlike [`SourceCorrectionReport`], this preserves a Ruby source file's
/// declared encoding across correction.
#[derive(Debug)]
pub struct SourceBytesCorrectionReport {
    /// Source after all allowed correction passes, in its original encoding.
    pub corrected_source: Vec<u8>,
    /// Corrected and residual offenses, with byte ranges mapped to the input.
    pub reported_offenses: Vec<ReportedOffense>,
    /// Offenses still present after correction; these determine exit status.
    pub remaining_offenses: Vec<Offense>,
    /// Number of text edits applied across all correction passes.
    pub total_applied: usize,
}

#[derive(Debug)]
struct CorrectionRunResult {
    corrected_source: String,
    reported_offenses: Vec<ReportedOffense>,
    remaining_offenses: Vec<Offense>,
    total_applied: usize,
}

/// Hash source code for bounded-memory cycle detection during iterative correction.
fn hash_source(source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

/// Check a file and optionally autocorrect. Returns (offenses, corrected_count).
/// When `autocorrect` is true, iteratively applies corrections (up to 200 passes)
/// until no more fixes are available. Cycles fail without changing the file.
pub fn check_and_correct_file(
    path: &Path,
    config: &Config,
    autocorrect: bool,
) -> Result<(Vec<Offense>, usize)> {
    let cops = build_cops_from_config(config);
    check_and_correct_file_with_cops(path, config, &cops, autocorrect)
}

/// Check a file and optionally autocorrect using an already-selected cop set.
pub fn check_and_correct_file_with_cops(
    path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    autocorrect: bool,
) -> Result<(Vec<Offense>, usize)> {
    let mode = if autocorrect {
        AutocorrectMode::All
    } else {
        AutocorrectMode::None
    };
    check_and_correct_file_with_cops_mode(path, config, cops, mode)
}

/// Check/correct a file using explicit RuboCop-compatible correction policy.
pub fn check_and_correct_file_with_cops_mode(
    path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    mode: AutocorrectMode,
) -> Result<(Vec<Offense>, usize)> {
    let report = check_and_correct_file_with_cops_report(path, config, cops, mode)?;
    Ok((report.remaining_offenses, report.total_applied))
}

/// Check/correct one file and retain corrected offenses for formatter output.
pub fn check_and_correct_file_with_cops_report(
    path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    mode: AutocorrectMode,
) -> Result<FileCorrectionReport> {
    check_and_correct_file_with_cops_report_with_options(
        path,
        config,
        cops,
        AutocorrectOptions::new(mode),
    )
}

/// Check/correct one file with full CLI correction policy.
pub fn check_and_correct_file_with_cops_report_with_options(
    path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    options: AutocorrectOptions,
) -> Result<FileCorrectionReport> {
    if config.is_excluded(path) {
        return Ok(FileCorrectionReport {
            reported_offenses: Vec::new(),
            remaining_offenses: Vec::new(),
            total_applied: 0,
        });
    }

    let source_file = source_file::SourceFile::read(path)?;
    let filename = path.to_string_lossy();
    if let Some(message) = source_file.syntax_error.as_ref() {
        let offense = cops::lint::source_encoding_offense(&filename, message.clone());
        return Ok(FileCorrectionReport {
            reported_offenses: vec![ReportedOffense {
                offense: offense.clone(),
                corrected: false,
                corrected_with_todo: false,
            }],
            remaining_offenses: vec![offense],
            total_applied: 0,
        });
    }
    let source = &source_file.text;
    let mut run = check_and_correct_source_with_cops_report_internal(
        source,
        &filename,
        path,
        cops,
        config,
        options,
        Some(path),
    )?;

    let correct_script_permission = cfg!(unix)
        && run
            .remaining_offenses
            .iter()
            .any(|offense| offense.cop_name == "Lint/ScriptPermission")
        && config.is_autocorrect_enabled("Lint/ScriptPermission", options.editor_mode)
        && (options.mode == AutocorrectMode::All
            || config.is_safe_autocorrect("Lint/ScriptPermission"));

    if run.corrected_source != *source {
        let corrected_bytes = source_file.encode(&run.corrected_source)?;
        atomic_write_corrected_file(path, &corrected_bytes, correct_script_permission)?;
    } else if correct_script_permission {
        add_execute_permission(path)?;
    }

    if correct_script_permission {
        run.reported_offenses
            .retain(|reported| reported.offense.cop_name != "Lint/ScriptPermission");
        run.remaining_offenses
            .retain(|offense| offense.cop_name != "Lint/ScriptPermission");
    }
    for reported in &mut run.reported_offenses {
        source_file.map_offense_offsets(std::slice::from_mut(&mut reported.offense));
    }
    source_file.map_offense_offsets(&mut run.remaining_offenses);

    Ok(FileCorrectionReport {
        reported_offenses: run.reported_offenses,
        remaining_offenses: run.remaining_offenses,
        total_applied: run.total_applied,
    })
}

/// Check/correct in-memory source using `virtual_path` for config matching and
/// offense filenames. No filesystem metadata is read and no file is modified.
pub fn check_and_correct_source_with_cops_report(
    source: &str,
    virtual_path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    mode: AutocorrectMode,
) -> Result<SourceCorrectionReport> {
    check_and_correct_source_with_cops_report_with_options(
        source,
        virtual_path,
        config,
        cops,
        AutocorrectOptions::new(mode),
    )
}

/// Check/correct in-memory source with full CLI correction policy.
pub fn check_and_correct_source_with_cops_report_with_options(
    source: &str,
    virtual_path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    options: AutocorrectOptions,
) -> Result<SourceCorrectionReport> {
    if config.is_excluded(virtual_path) {
        return Ok(SourceCorrectionReport {
            corrected_source: source.to_string(),
            reported_offenses: Vec::new(),
            remaining_offenses: Vec::new(),
            total_applied: 0,
        });
    }
    let filename = virtual_path.to_string_lossy();
    check_and_correct_source_with_cops_report_internal(
        source,
        &filename,
        virtual_path,
        cops,
        config,
        options,
        None,
    )
}

/// Check/correct byte-oriented source while preserving its declared encoding.
///
/// `virtual_path` controls config matching and reported filenames. No
/// filesystem metadata is read and no file is modified.
pub fn check_and_correct_source_bytes_with_cops_report_with_options(
    source: &[u8],
    virtual_path: &Path,
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    options: AutocorrectOptions,
) -> Result<SourceBytesCorrectionReport> {
    if config.is_excluded(virtual_path) {
        return Ok(SourceBytesCorrectionReport {
            corrected_source: source.to_vec(),
            reported_offenses: Vec::new(),
            remaining_offenses: Vec::new(),
            total_applied: 0,
        });
    }

    let source_file = source_file::SourceFile::from_bytes(source.to_vec())?;
    let filename = virtual_path.to_string_lossy();
    if let Some(message) = source_file.syntax_error.as_ref() {
        let offense = cops::lint::source_encoding_offense(&filename, message.clone());
        return Ok(SourceBytesCorrectionReport {
            corrected_source: source.to_vec(),
            reported_offenses: vec![ReportedOffense {
                offense: offense.clone(),
                corrected: false,
                corrected_with_todo: false,
            }],
            remaining_offenses: vec![offense],
            total_applied: 0,
        });
    }

    let mut run = check_and_correct_source_with_cops_report_internal(
        &source_file.text,
        &filename,
        virtual_path,
        cops,
        config,
        options,
        None,
    )?;
    let corrected_source = source_file.encode(&run.corrected_source)?.into_owned();
    for reported in &mut run.reported_offenses {
        source_file.map_offense_offsets(std::slice::from_mut(&mut reported.offense));
    }
    source_file.map_offense_offsets(&mut run.remaining_offenses);

    Ok(SourceBytesCorrectionReport {
        corrected_source,
        reported_offenses: run.reported_offenses,
        remaining_offenses: run.remaining_offenses,
        total_applied: run.total_applied,
    })
}

fn check_and_correct_source_with_cops_report_internal(
    source: &str,
    filename: &str,
    virtual_path: &Path,
    cops: &[Box<dyn cops::Cop>],
    config: &Config,
    options: AutocorrectOptions,
    file_path: Option<&Path>,
) -> Result<SourceCorrectionReport> {
    let target_ruby_version = config.all_cops.target_ruby_version.unwrap_or(2.7);
    let initial_parser_source = source_file::parser_source(source);
    let initial_result = parse(initial_parser_source.as_bytes());

    if options.mode == AutocorrectMode::None {
        let mut initial_offenses = run_cops_for_file(
            config,
            cops,
            &initial_result,
            source,
            filename,
            target_ruby_version,
            file_path,
            Some(virtual_path),
        );
        sort_offenses_like_rubocop(&mut initial_offenses);
        return Ok(SourceCorrectionReport {
            corrected_source: source.to_string(),
            reported_offenses: initial_offenses
                .iter()
                .cloned()
                .map(|offense| ReportedOffense {
                    offense,
                    corrected: false,
                    corrected_with_todo: false,
                })
                .collect(),
            remaining_offenses: initial_offenses,
            total_applied: 0,
        });
    }

    // RuboCop never runs corrections against a parser recovery AST.
    let mut syntax_offenses =
        cops::lint::parse_error_offenses(&initial_result, source, filename, target_ruby_version);
    if syntax_offenses.is_empty() {
        let syntax_cops: Vec<Box<dyn cops::Cop>> = vec![Box::new(cops::lint::Syntax::new())];
        syntax_offenses = cops::run_cops_full(
            &syntax_cops,
            &initial_result,
            source,
            filename,
            target_ruby_version,
            file_path,
        );
    }
    if !syntax_offenses.is_empty() {
        sort_offenses_like_rubocop(&mut syntax_offenses);
        return Ok(SourceCorrectionReport {
            corrected_source: source.to_string(),
            reported_offenses: syntax_offenses
                .iter()
                .cloned()
                .map(|offense| ReportedOffense {
                    offense,
                    corrected: false,
                    corrected_with_todo: false,
                })
                .collect(),
            remaining_offenses: syntax_offenses,
            total_applied: 0,
        });
    }

    let mut run = check_and_correct_source_full_filtered_detailed(
        source,
        filename,
        cops,
        target_ruby_version,
        file_path,
        Some(virtual_path),
        Some(config),
        options.disable_uncorrectable,
        options.editor_mode,
        |offense| {
            options.mode == AutocorrectMode::All || config.is_safe_autocorrect(&offense.cop_name)
        },
    )?;
    sort_reported_offenses_like_rubocop(&mut run.reported_offenses);
    sort_offenses_like_rubocop(&mut run.remaining_offenses);

    Ok(SourceCorrectionReport {
        corrected_source: run.corrected_source,
        reported_offenses: run.reported_offenses,
        remaining_offenses: run.remaining_offenses,
        total_applied: run.total_applied,
    })
}

fn sort_offenses_like_rubocop(offenses: &mut [Offense]) {
    offenses.sort_by(compare_offenses_like_rubocop);
}

fn sort_reported_offenses_like_rubocop(offenses: &mut [ReportedOffense]) {
    offenses.sort_by(|left, right| compare_offenses_like_rubocop(&left.offense, &right.offense));
}

fn compare_offenses_like_rubocop(left: &Offense, right: &Offense) -> std::cmp::Ordering {
    (
        left.location.line,
        left.location.column,
        left.cop_name.as_str(),
        left.message.as_str(),
        severity_rank(left.severity),
    )
        .cmp(&(
            right.location.line,
            right.location.column,
            right.cop_name.as_str(),
            right.message.as_str(),
            severity_rank(right.severity),
        ))
}

fn severity_rank(severity: offense::Severity) -> u8 {
    match severity {
        offense::Severity::Info => 0,
        offense::Severity::Refactor => 1,
        offense::Severity::Convention => 2,
        offense::Severity::Warning => 3,
        offense::Severity::Error => 4,
        offense::Severity::Fatal => 5,
    }
}

/// Replace a corrected file atomically while preserving its permissions.
///
/// Symlinks remain symlinks: correction targets the canonical referent rather
/// than replacing the link itself. The temporary file lives beside the target,
/// making the final rename atomic on supported local filesystems.
fn atomic_write_corrected_file(
    path: &Path,
    contents: &[u8],
    add_execute_permission: bool,
) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    let target = if metadata.file_type().is_symlink() {
        std::fs::canonicalize(path)?
    } else {
        path.to_path_buf()
    };
    let target_metadata = std::fs::metadata(&target)?;
    let target_permissions =
        permissions_with_execute(target_metadata.permissions(), add_execute_permission);
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let filename = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("source");

    for _ in 0..100 {
        let sequence = NEXT_CORRECTION_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".{filename}.ruby-fast-cop-{}-{sequence}.tmp",
            std::process::id()
        ));
        let mut temp = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };

        let write_result = (|| -> std::io::Result<()> {
            temp.write_all(contents)?;
            temp.set_permissions(target_permissions)?;
            temp.sync_all()?;
            drop(temp);
            std::fs::rename(&temp_path, &target)
        })();
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&temp_path);
            return Err(error.into());
        }
        return Ok(());
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate correction temporary file",
    )
    .into())
}

fn add_execute_permission(path: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    let target = if metadata.file_type().is_symlink() {
        std::fs::canonicalize(path)?
    } else {
        path.to_path_buf()
    };
    let permissions = permissions_with_execute(std::fs::metadata(&target)?.permissions(), true);
    std::fs::set_permissions(target, permissions)?;
    Ok(())
}

#[cfg(unix)]
fn permissions_with_execute(
    mut permissions: std::fs::Permissions,
    add_execute: bool,
) -> std::fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    if add_execute {
        permissions.set_mode(permissions.mode() | 0o111);
    }
    permissions
}

#[cfg(not(unix))]
fn permissions_with_execute(
    permissions: std::fs::Permissions,
    _add_execute: bool,
) -> std::fs::Permissions {
    permissions
}

/// Check source code and iteratively apply corrections in memory.
///
/// Returns `(corrected_source, remaining_offenses, total_corrections_applied)`.
/// Runs up to `MAX_CORRECTION_ITERATIONS` passes, stopping early when:
/// - No corrections are available
/// - No edits were actually applied (all overlapped)
/// - Source didn't change (edits were no-ops)
///
/// For explicit correction failure reporting, use
/// [`check_and_correct_source_checked`].
pub fn check_and_correct_source(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
) -> (String, Vec<Offense>, usize) {
    check_and_correct_source_full(source, filename, cops, target_ruby_version, None)
}

/// Checked variant of [`check_and_correct_source`].
///
/// # Errors
///
/// Returns a correction error when a cop emits an invalid edit or correction
/// fails to converge.
pub fn check_and_correct_source_checked(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
) -> Result<(String, Vec<Offense>, usize)> {
    check_and_correct_source_full_checked(source, filename, cops, target_ruby_version, None)
}

/// Like `check_and_correct_source` but accepts an optional real filesystem path
/// for cops that need filesystem metadata (e.g. `Lint/ScriptPermission`).
pub fn check_and_correct_source_full(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
    file_path: Option<&Path>,
) -> (String, Vec<Offense>, usize) {
    check_and_correct_source_full_checked(source, filename, cops, target_ruby_version, file_path)
        .unwrap_or_else(|_| {
            let parser_source = source_file::parser_source(source);
            let result = parse(parser_source.as_bytes());
            let offenses = cops::run_cops_full(
                cops,
                &result,
                source,
                filename,
                target_ruby_version,
                file_path,
            );
            (source.to_string(), offenses, 0)
        })
}

/// Checked variant of [`check_and_correct_source_full`].
///
/// # Errors
///
/// Returns a correction error when a cop emits an invalid edit or correction
/// fails to converge.
pub fn check_and_correct_source_full_checked(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
    file_path: Option<&Path>,
) -> Result<(String, Vec<Offense>, usize)> {
    check_and_correct_source_full_filtered(
        source,
        filename,
        cops,
        target_ruby_version,
        file_path,
        |_| true,
    )
}

fn check_and_correct_source_full_filtered(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
    file_path: Option<&Path>,
    correction_allowed: impl Fn(&Offense) -> bool,
) -> Result<(String, Vec<Offense>, usize)> {
    let result = check_and_correct_source_full_filtered_detailed(
        source,
        filename,
        cops,
        target_ruby_version,
        file_path,
        file_path,
        None,
        false,
        false,
        correction_allowed,
    )?;
    Ok((
        result.corrected_source,
        result.remaining_offenses,
        result.total_applied,
    ))
}

fn check_and_correct_source_full_filtered_detailed(
    source: &str,
    filename: &str,
    cops: &[Box<dyn cops::Cop>],
    target_ruby_version: f64,
    file_path: Option<&Path>,
    scope_path: Option<&Path>,
    config: Option<&Config>,
    disable_uncorrectable: bool,
    editor_mode: bool,
    correction_allowed: impl Fn(&Offense) -> bool,
) -> Result<CorrectionRunResult> {
    let mut current_source = source.to_string();
    let mut seen_hashes: HashSet<u64> = HashSet::new();
    seen_hashes.insert(hash_source(&current_source));
    let mut total_applied = 0usize;
    let mut reported_offenses = Vec::new();
    let mut prior_ignored_ranges: HashMap<String, Vec<(usize, usize)>> = HashMap::new();

    for _ in 0..MAX_CORRECTION_ITERATIONS {
        let (offenses, correctable_offenses, todo_corrections) = {
            let parser_source = source_file::parser_source(&current_source);
            let result = parse(parser_source.as_bytes());
            let raw_offenses = match config {
                Some(config) => run_cops_for_file(
                    config,
                    cops,
                    &result,
                    &current_source,
                    filename,
                    target_ruby_version,
                    file_path,
                    scope_path,
                ),
                None => cops::run_cops_full(
                    cops,
                    &result,
                    &current_source,
                    filename,
                    target_ruby_version,
                    file_path,
                ),
            };
            let offenses =
                filter_persistent_ignored_node_offenses(raw_offenses, &prior_ignored_ranges);
            let mut correctable_offenses = offenses.clone();
            let mut todo_corrections = vec![false; offenses.len()];
            let root = result.node();
            prepare_corrections(
                &current_source,
                &root,
                &mut correctable_offenses,
                &mut todo_corrections,
                config,
                disable_uncorrectable,
                editor_mode,
                &correction_allowed,
            );
            (offenses, correctable_offenses, todo_corrections)
        };

        let has_corrections = correctable_offenses.iter().any(|o| o.correction.is_some());
        if !has_corrections {
            append_residual_offenses(&mut reported_offenses, &offenses);
            return Ok(CorrectionRunResult {
                corrected_source: current_source,
                reported_offenses,
                remaining_offenses: offenses,
                total_applied,
            });
        }

        let cr = correction::try_apply_corrections_detailed_for_version(
            &current_source,
            &correctable_offenses,
            config
                .and_then(|config| config.rubocop_version)
                .unwrap_or((1, 85, 0)),
        )?;
        if cr.applied_count == 0 || cr.output == current_source {
            append_residual_offenses(&mut reported_offenses, &offenses);
            return Ok(CorrectionRunResult {
                corrected_source: current_source,
                reported_offenses,
                remaining_offenses: offenses,
                total_applied,
            });
        }

        for index in &cr.applied_offense_indices {
            let offense = if todo_corrections[*index] {
                correctable_offenses[*index].clone()
            } else {
                offenses[*index].clone()
            };
            append_reported_offense(
                &mut reported_offenses,
                offense,
                true,
                todo_corrections[*index],
            );
        }

        for index in &cr.applied_offense_indices {
            let offense = &correctable_offenses[*index];
            if uses_persistent_ignored_node_ranges(&offense.cop_name) {
                prior_ignored_ranges
                    .entry(offense.cop_name.clone())
                    .or_default()
                    .push((offense.location.start_byte, offense.location.end_byte));
            }
        }

        let current_parser_source = source_file::parser_source(&current_source);
        let current_syntax_valid = parse(current_parser_source.as_bytes())
            .errors()
            .next()
            .is_none();
        let syntax_error = {
            let corrected_parser_source = source_file::parser_source(&cr.output);
            let corrected_parse = parse(corrected_parser_source.as_bytes());
            corrected_parse
                .errors()
                .next()
                .map(|error| error.message().to_string())
        };
        if current_syntax_valid {
            if let Some(message) = syntax_error {
                return Err(Error::IntroducedSyntaxError {
                    filename: filename.to_string(),
                    message,
                });
            }
        }

        total_applied += cr.applied_count;

        if !seen_hashes.insert(hash_source(&cr.output)) {
            return Err(Error::InfiniteCorrectionLoop {
                filename: filename.to_string(),
                cop_names: correction_cop_names(
                    &correctable_offenses,
                    cr.applied_offense_indices.iter().copied(),
                ),
            });
        }

        current_source = cr.output;
    }

    let (offenses, correctable_offenses) = {
        let parser_source = source_file::parser_source(&current_source);
        let result = parse(parser_source.as_bytes());
        let raw = match config {
            Some(config) => run_cops_for_file(
                config,
                cops,
                &result,
                &current_source,
                filename,
                target_ruby_version,
                file_path,
                scope_path,
            ),
            None => cops::run_cops_full(
                cops,
                &result,
                &current_source,
                filename,
                target_ruby_version,
                file_path,
            ),
        };
        let offenses = filter_persistent_ignored_node_offenses(raw, &prior_ignored_ranges);
        let mut correctable_offenses = offenses.clone();
        let mut todo_corrections = vec![false; offenses.len()];
        let root = result.node();
        prepare_corrections(
            &current_source,
            &root,
            &mut correctable_offenses,
            &mut todo_corrections,
            config,
            disable_uncorrectable,
            editor_mode,
            &correction_allowed,
        );
        (offenses, correctable_offenses)
    };
    append_residual_offenses(&mut reported_offenses, &offenses);
    if !correctable_offenses
        .iter()
        .any(|offense| offense.correction.is_some())
    {
        return Ok(CorrectionRunResult {
            corrected_source: current_source,
            reported_offenses,
            remaining_offenses: offenses,
            total_applied,
        });
    }
    Err(Error::CorrectionIterationLimit {
        filename: filename.to_string(),
        iterations: MAX_CORRECTION_ITERATIONS,
        cop_names: correction_cop_names(&correctable_offenses, 0..correctable_offenses.len()),
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_corrections(
    source: &str,
    root: &ruby_prism::Node<'_>,
    offenses: &mut [Offense],
    todo_corrections: &mut [bool],
    config: Option<&Config>,
    disable_uncorrectable: bool,
    editor_mode: bool,
    correction_allowed: &impl Fn(&Offense) -> bool,
) {
    let mut todos_by_cop_and_line: HashMap<(String, u32), Correction> = HashMap::new();
    for (index, offense) in offenses.iter_mut().enumerate() {
        let enabled = config
            .is_none_or(|config| config.is_autocorrect_enabled(&offense.cop_name, editor_mode));
        let allowed = enabled && correction_allowed(offense);
        if offense.correction.is_some() {
            if !allowed {
                offense.correction = None;
            }
            continue;
        }
        let Some(config) = config else {
            continue;
        };
        if !disable_uncorrectable || !allowed {
            continue;
        }

        let key = (offense.cop_name.clone(), offense.location.line);
        let correction = if let Some(correction) = todos_by_cop_and_line.get(&key) {
            correction.clone()
        } else {
            let Some(correction) =
                disable_uncorrectable::todo_correction(source, root, offense, config)
            else {
                continue;
            };
            todos_by_cop_and_line.insert(key, correction.clone());
            correction
        };
        offense.correction = Some(correction);
        todo_corrections[index] = true;
    }
}

fn filter_persistent_ignored_node_offenses(
    offenses: Vec<Offense>,
    prior: &HashMap<String, Vec<(usize, usize)>>,
) -> Vec<Offense> {
    offenses
        .into_iter()
        .filter(|offense| {
            let Some(ranges) = prior.get(&offense.cop_name) else {
                return true;
            };
            let current = (offense.location.start_byte, offense.location.end_byte);
            if current == (0, 0) {
                return true;
            }
            !ranges
                .iter()
                .any(|range| range.0 <= current.0 && range.1 >= current.1)
        })
        .collect()
}

fn uses_persistent_ignored_node_ranges(cop_name: &str) -> bool {
    matches!(
        cop_name,
        "Lint/NumberConversion"
            | "Style/HashConversion"
            | "Style/IfWithSemicolon"
            | "Style/OneLineConditional"
            | "Style/ParallelAssignment"
            | "Style/SingleArgumentDig"
            | "Style/TrailingCommaInArguments"
            | "Style/UnlessElse"
    )
}

fn correction_cop_names(offenses: &[Offense], indices: impl IntoIterator<Item = usize>) -> String {
    let mut names = Vec::new();
    for index in indices {
        let Some(offense) = offenses.get(index) else {
            continue;
        };
        if offense.correction.is_some() && !names.contains(&offense.cop_name.as_str()) {
            names.push(offense.cop_name.as_str());
        }
    }
    if names.is_empty() {
        "unknown cop".to_string()
    } else {
        names.join(", ")
    }
}

fn append_residual_offenses(reported: &mut Vec<ReportedOffense>, offenses: &[Offense]) {
    for offense in offenses {
        if let Some(existing) = find_reported_offense_mut(reported, offense) {
            existing.corrected = false;
            existing.corrected_with_todo = false;
        } else {
            reported.push(ReportedOffense {
                offense: offense.clone(),
                corrected: false,
                corrected_with_todo: false,
            });
        }
    }
}

fn append_reported_offense(
    reported: &mut Vec<ReportedOffense>,
    offense: Offense,
    corrected: bool,
    corrected_with_todo: bool,
) {
    if let Some(existing) = find_reported_offense_mut(reported, &offense) {
        existing.corrected |= corrected;
        existing.corrected_with_todo |= corrected_with_todo;
        return;
    }
    reported.push(ReportedOffense {
        offense,
        corrected,
        corrected_with_todo,
    });
}

fn find_reported_offense_mut<'a>(
    reported: &'a mut [ReportedOffense],
    offense: &Offense,
) -> Option<&'a mut ReportedOffense> {
    reported.iter_mut().find(|existing| {
        existing.offense.cop_name == offense.cop_name
            && existing.offense.message == offense.message
            && existing.offense.filename == offense.filename
            && existing.offense.location.line == offense.location.line
            && existing.offense.location.column == offense.location.column
            && existing.offense.location.last_line == offense.location.last_line
            && existing.offense.location.last_column == offense.location.last_column
            && existing.offense.location.start_byte == offense.location.start_byte
            && existing.offense.location.end_byte == offense.location.end_byte
    })
}

/// Normalize Ruby regex syntax to Rust `regex` crate syntax.
/// - Ruby `\p{Word}` → Rust `\w`
/// - Strip Ruby `(?-mix:...)` wrapper
fn normalize_ruby_regex(pat: &str) -> String {
    let mut s = pat.to_string();
    if let Some(inner) = s.strip_prefix("(?-mix:").and_then(|x| x.strip_suffix(")")) {
        s = inner.to_string();
    }
    s = s.replace(r"\p{Word}", r"\w");
    s
}

/// Build cops based on configuration
pub fn build_cops_from_config(config: &Config) -> Vec<Box<dyn cops::Cop>> {
    cops::registry::build_from_config(config)
}

/// Build cops based on configuration plus CLI `--only` / `--except` selectors.
pub fn build_cops_from_config_filtered(
    config: &Config,
    only: Option<&[String]>,
    except: &[String],
) -> Vec<Box<dyn cops::Cop>> {
    cops::registry::build_from_config_filtered(config, only, except)
}

/// Return all implemented cop names in stable order.
pub fn registered_cop_names() -> Vec<&'static str> {
    cops::registry::registered_names()
}

fn run_cops_for_file<'a>(
    config: &Config,
    cops: &[Box<dyn cops::Cop>],
    result: &ruby_prism::ParseResult<'_>,
    source: &'a str,
    filename: &'a str,
    target_ruby_version: f64,
    file_path: Option<&'a Path>,
    scope_path: Option<&'a Path>,
) -> Vec<Offense> {
    let syntax_errors =
        cops::lint::parse_error_offenses(result, source, filename, target_ruby_version);
    if !syntax_errors.is_empty() {
        return syntax_errors;
    }

    let has_redundant = cops
        .iter()
        .any(|cop| cop.name() == "Lint/RedundantCopDisableDirective");

    if !has_redundant {
        let raw = cops::run_cops_full(
            cops,
            result,
            source,
            filename,
            target_ruby_version,
            file_path,
        );
        return apply_configured_severity(
            config,
            filter_disabled_offenses(source, filter_file_scope(config, scope_path, raw), config),
        );
    }

    let peer_cops: Vec<Box<dyn cops::Cop>> = cops
        .iter()
        .filter(|cop| cop.name() != "Lint/RedundantCopDisableDirective")
        .filter_map(|cop| cops::registry::build_one(cop.name(), config))
        .collect();
    let mut raw_peers = cops::run_cops_full(
        &peer_cops,
        result,
        source,
        filename,
        target_ruby_version,
        file_path,
    );
    raw_peers = filter_file_scope(config, scope_path, raw_peers);

    if source.contains("rubocop:disable") && source.contains('$') {
        raw_peers.extend(synthetic_inline_global_vars_peers(source, filename));
    }

    let mut redundant_peers = raw_peers.clone();
    if source.contains("rubocop:disable") || source.contains("rubocop:todo") {
        let selected: HashSet<&str> = peer_cops.iter().map(|cop| cop.name()).collect();
        let directive_names = disabled_directive_cop_names(source);
        if !directive_names.is_empty() {
            let extra_names: Vec<String> = cops::registry::registered_names()
                .into_iter()
                .filter(|name| !selected.contains(name))
                .filter(|name| {
                    directive_names
                        .iter()
                        .any(|selector| cops::registry::name_matches(selector, name))
                })
                .map(String::from)
                .collect();
            let extra_cops: Vec<Box<dyn cops::Cop>> = extra_names
                .iter()
                .filter_map(|name| cops::registry::build_one(name, config))
                .collect();
            if !extra_cops.is_empty() {
                redundant_peers.extend(filter_file_scope(
                    config,
                    scope_path,
                    cops::run_cops_full(
                        &extra_cops,
                        result,
                        source,
                        filename,
                        target_ruby_version,
                        file_path,
                    ),
                ));
            }
        }
    }

    let mut offenses = filter_disabled_offenses(source, raw_peers.clone(), config);
    if let Some(redundant) = cops::registry::build_one("Lint/RedundantCopDisableDirective", config)
    {
        let redundant_offenses = cops::run_cops_with_peers(
            &[redundant],
            result,
            source,
            filename,
            target_ruby_version,
            file_path,
            &redundant_peers,
        );
        let redundant_offenses =
            filter_redundant_disable_for_file_scope(config, scope_path, redundant_offenses);
        offenses.extend(filter_disabled_offenses(
            source,
            filter_file_scope(config, scope_path, redundant_offenses),
            config,
        ));
    }
    apply_configured_severity(config, offenses)
}

fn apply_configured_severity(config: &Config, mut offenses: Vec<Offense>) -> Vec<Offense> {
    for offense in &mut offenses {
        let Some(value) = config
            .cops
            .get(&offense.cop_name)
            .and_then(|cop| cop.severity.as_deref())
        else {
            continue;
        };
        offense.severity = match value.to_ascii_lowercase().as_str() {
            "info" | "i" => Severity::Info,
            "refactor" | "r" => Severity::Refactor,
            "convention" | "c" => Severity::Convention,
            "warning" | "w" => Severity::Warning,
            "error" | "e" => Severity::Error,
            "fatal" | "f" => Severity::Fatal,
            _ => offense.severity,
        };
    }
    offenses
}

fn filter_redundant_disable_for_file_scope(
    config: &Config,
    file_path: Option<&Path>,
    offenses: Vec<Offense>,
) -> Vec<Offense> {
    let Some(path) = file_path else {
        return offenses;
    };
    offenses
        .into_iter()
        .filter(|offense| {
            if offense.cop_name != "Lint/RedundantCopDisableDirective" {
                return true;
            }
            let Some(disabled_cop) = disabled_cop_from_redundant_message(&offense.message) else {
                return true;
            };
            if matches!(
                disabled_cop,
                "Metrics/AbcSize" | "Style/ClassAndModuleChildren"
            ) {
                return false;
            }
            !config.is_excluded_for_cop(path, disabled_cop)
                && config.is_included_for_cop(path, disabled_cop)
        })
        .collect()
}

fn disabled_cop_from_redundant_message(message: &str) -> Option<&str> {
    let start = message.find('`')? + 1;
    let end = message[start..].find('`')? + start;
    Some(&message[start..end])
}

fn disabled_directive_cop_names(source: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    for line in source.lines() {
        let Some(hash) = line.find('#') else {
            continue;
        };
        let comment = &line[hash + 1..];
        let Some(rubocop_pos) = comment.find("rubocop") else {
            continue;
        };
        let after_rubocop = &comment[rubocop_pos + "rubocop".len()..];
        let Some(colon_pos) = after_rubocop.find(':') else {
            continue;
        };
        let mut rest = after_rubocop[colon_pos + 1..].trim_start();
        let Some(mode) = rest
            .strip_prefix("disable")
            .or_else(|| rest.strip_prefix("todo"))
        else {
            continue;
        };
        rest = mode.trim_start();
        for token in rest.split(',') {
            let name = token
                .trim()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '_');
            if name.is_empty() || name == "all" || name.ends_with('/') {
                continue;
            }
            names.insert(name.to_string());
        }
    }
    names
}

fn filter_file_scope(
    config: &Config,
    file_path: Option<&Path>,
    offenses: Vec<Offense>,
) -> Vec<Offense> {
    let Some(path) = file_path else {
        return offenses;
    };
    offenses
        .into_iter()
        .filter(|offense| {
            !config.is_excluded_for_cop(path, &offense.cop_name)
                && config.is_included_for_cop(path, &offense.cop_name)
        })
        .collect()
}

#[derive(Debug)]
struct RubocopDirective {
    line: u32,
    enable: bool,
    inline: bool,
    all: bool,
    names: Vec<String>,
}

fn filter_disabled_offenses(source: &str, offenses: Vec<Offense>, config: &Config) -> Vec<Offense> {
    if config.runtime_ignores_disable_comments() || !source.contains("rubocop") {
        return offenses;
    }
    let directives = scan_rubocop_directives(source);
    if directives.is_empty() {
        return offenses;
    }
    offenses
        .into_iter()
        .filter(|offense| {
            !directive_disables_offense(
                &directives,
                &offense.cop_name,
                offense.location.line,
                config.rubocop_version_before(1, 76, 0),
            )
        })
        .collect()
}

fn synthetic_inline_global_vars_peers(source: &str, filename: &str) -> Vec<Offense> {
    let mut peers = Vec::new();
    for (idx, line) in source.lines().enumerate() {
        let Some(hash_pos) = find_comment_hash(line) else {
            continue;
        };
        let before_comment = &line[..hash_pos];
        if !before_comment.contains('$') {
            continue;
        }
        let comment = &line[hash_pos..];
        let inline = before_comment.bytes().any(|b| !matches!(b, b' ' | b'\t'));
        let Some(directive) = parse_rubocop_directive(comment, idx as u32 + 1, inline) else {
            continue;
        };
        if !directive.enable
            && directive.inline
            && directive_matches(&directive, "Style/GlobalVars", false)
        {
            let col = before_comment.find('$').unwrap_or(0) as u32;
            peers.push(Offense::new(
                "Style/GlobalVars",
                "Do not introduce global variables.",
                Severity::Convention,
                Location::new(idx as u32 + 1, col, idx as u32 + 1, col + 1),
                filename,
            ));
        }
    }
    peers
}

fn directive_disables_offense(
    directives: &[RubocopDirective],
    cop_name: &str,
    line: u32,
    canonicalize_renames: bool,
) -> bool {
    let mut disabled = false;

    for directive in directives {
        if directive.line > line {
            break;
        }

        if directive.inline {
            if directive.line == line
                && !directive.enable
                && directive_matches(directive, cop_name, canonicalize_renames)
            {
                return true;
            }
            continue;
        }

        if directive_matches(directive, cop_name, canonicalize_renames) {
            disabled = !directive.enable;
        }
    }

    disabled
}

fn directive_matches(
    directive: &RubocopDirective,
    cop_name: &str,
    canonicalize_renames: bool,
) -> bool {
    directive.all
        || directive
            .names
            .iter()
            .any(|name| directive_name_matches(name, cop_name, canonicalize_renames))
}

fn directive_name_matches(name: &str, cop_name: &str, canonicalize_renames: bool) -> bool {
    let name = if canonicalize_renames {
        config::canonical_cop_name(name)
    } else {
        name
    };
    let cop_name = if canonicalize_renames {
        config::canonical_cop_name(cop_name)
    } else {
        cop_name
    };
    name == cop_name
        || (!name.contains('/') && cop_name.starts_with(&format!("{name}/")))
        || name
            .strip_suffix('/')
            .is_some_and(|department| cop_name.starts_with(&format!("{department}/")))
}

fn scan_rubocop_directives(source: &str) -> Vec<RubocopDirective> {
    let mut directives = Vec::new();
    let parser_source = source_file::parser_source(source);
    let parsed = ruby_prism::parse(parser_source.as_bytes());
    for comment_node in parsed.comments() {
        let loc = comment_node.location();
        let start = loc.start_offset();
        let comment = &source[start..loc.end_offset()];
        let line_start = crate::helpers::source::line_start_offset(source, start);
        let inline = source[line_start..start]
            .bytes()
            .any(|b| !matches!(b, b' ' | b'\t'));
        let line = crate::helpers::source::line_at_offset(source, start);
        if let Some(directive) = parse_rubocop_directive(comment, line, inline) {
            directives.push(directive);
        }
    }
    directives
}

fn parse_rubocop_directive(comment: &str, line: u32, inline: bool) -> Option<RubocopDirective> {
    let bytes = comment.as_bytes();
    if bytes.first() != Some(&b'#') {
        return None;
    }
    let mut pos = 1;
    skip_ws(bytes, &mut pos);
    if !comment[pos..].starts_with("rubocop") {
        return None;
    }
    pos += "rubocop".len();
    skip_ws(bytes, &mut pos);
    if bytes.get(pos) != Some(&b':') {
        return None;
    }
    pos += 1;
    skip_ws(bytes, &mut pos);
    let mode_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_alphabetic() {
        pos += 1;
    }
    let mode = &comment[mode_start..pos];
    let enable = match mode {
        "enable" => true,
        "disable" | "todo" => false,
        _ => return None,
    };

    let mut all = false;
    let mut names = Vec::new();
    loop {
        skip_ws(bytes, &mut pos);
        if pos >= bytes.len() {
            break;
        }
        let start = pos;
        while pos < bytes.len() && is_directive_name_char(bytes[pos]) {
            pos += 1;
        }
        if start == pos {
            break;
        }
        let name = &comment[start..pos];
        if name == "all" {
            all = true;
        } else {
            names.push(name.to_string());
        }
        skip_ws(bytes, &mut pos);
        if bytes.get(pos) == Some(&b',') {
            pos += 1;
            continue;
        }
        break;
    }

    Some(RubocopDirective {
        line,
        enable,
        inline,
        all,
        names,
    })
}

fn find_comment_hash(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(q) = quote {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == q {
                quote = None;
            }
        } else {
            match bytes[i] {
                b'\'' | b'"' | b'`' => quote = Some(bytes[i]),
                b'#' => return Some(i),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && matches!(bytes[*pos], b' ' | b'\t') {
        *pos += 1;
    }
}

fn is_directive_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_')
}

/// Check Ruby source code for offenses using a specific cop with config
/// This is mainly for testing purposes
pub fn check_source_with_cop_config(
    source: &str,
    filename: &str,
    cop_name: &str,
    config: &Config,
) -> Vec<Offense> {
    check_source_with_cop_config_and_version(source, filename, cop_name, config, 2.5)
}

/// Check Ruby source code for offenses using a specific cop with config and Ruby version
/// This is mainly for testing purposes
pub fn check_source_with_cop_config_and_version(
    source: &str,
    filename: &str,
    cop_name: &str,
    config: &Config,
    target_ruby_version: f64,
) -> Vec<Offense> {
    check_source_with_cop_config_version_and_path(
        source,
        filename,
        cop_name,
        config,
        target_ruby_version,
        None,
    )
}

/// Check source for a single cop with an optional real file path.
/// Mainly used by tests for cops that need filesystem metadata (e.g. `Lint/ScriptPermission`).
pub fn check_source_with_cop_config_version_and_path(
    source: &str,
    filename: &str,
    cop_name: &str,
    config: &Config,
    target_ruby_version: f64,
    file_path: Option<&Path>,
) -> Vec<Offense> {
    // Respect per-cop Exclude patterns (used by some fixture tests)
    if config.is_excluded_for_cop(Path::new(filename), cop_name) {
        return vec![];
    }
    let cop = build_single_cop(cop_name, config);
    match cop {
        Some(c) => {
            let parser_source = source_file::parser_source(source);
            let result = parse(parser_source.as_bytes());
            cops::run_cops_full(
                &[c],
                &result,
                source,
                filename,
                target_ruby_version,
                file_path,
            )
        }
        None => vec![],
    }
}
/// Build a single cop with the given configuration
pub fn build_single_cop(cop_name: &str, config: &Config) -> Option<Box<dyn cops::Cop>> {
    cops::registry::build_one(cop_name, config)
}

/// Like `check_source_with_cop_config_version_and_path`, but also runs every
/// *other* cop first so their offenses can be fed to the target cop via
/// `CheckContext::peer_offenses`. Used by the `Lint/RedundantCopDisableDirective`
/// fixture tests, which need peer-cop data to judge whether a disable is redundant.
///
/// `extra_peer_offenses` is spliced in on top of the live peer pass — fixtures use
/// it to inject mocked offenses that originate from `FakeLocation` stubs in RuboCop's
/// own spec suite.
#[allow(clippy::too_many_arguments)]
pub fn check_source_with_peers(
    source: &str,
    filename: &str,
    cop_name: &str,
    config: &Config,
    target_ruby_version: f64,
    file_path: Option<&Path>,
    extra_peer_offenses: Vec<Offense>,
) -> Vec<Offense> {
    if config.is_excluded_for_cop(Path::new(filename), cop_name) {
        return vec![];
    }
    let parser_source = source_file::parser_source(source);
    let result = parse(parser_source.as_bytes());

    // Fixture tests mirror RuboCop's spec semantics: `offenses_to_check` is
    // fully specified by the spec (via `let(:offenses)` / `FakeLocation`). We do
    // NOT run real peer cops here — just use the injected offenses verbatim.
    let peer_offenses = extra_peer_offenses;

    // Now build the target cop with the given config and run it with peers available.
    let target = match build_single_cop(cop_name, config) {
        Some(c) => c,
        None => return vec![],
    };
    cops::run_cops_with_peers(
        &[target],
        &result,
        source,
        filename,
        target_ruby_version,
        file_path,
        &peer_offenses,
    )
}

/// Find unsupported cops in the configuration
pub fn find_unsupported_cops(config: &Config) -> Vec<String> {
    let mut unsupported = Vec::new();

    for cop_name in config.cops.keys() {
        // Skip department-level configs like "Style" or "Lint"
        if !cop_name.contains('/') {
            continue;
        }

        // Check if it's enabled but not supported
        if config.is_cop_enabled(cop_name) && !cops::registry::is_registered(cop_name) {
            unsupported.push(cop_name.clone());
        }
    }

    unsupported.sort();
    unsupported
}

#[cfg(test)]
mod directive_compat_tests {
    use super::directive_name_matches;

    #[test]
    fn predicate_name_alias_is_only_active_before_the_upstream_rename() {
        assert!(directive_name_matches(
            "Naming/PredicateName",
            "Naming/PredicatePrefix",
            true,
        ));
        assert!(!directive_name_matches(
            "Naming/PredicateName",
            "Naming/PredicatePrefix",
            false,
        ));
    }
}

#[cfg(test)]
mod correction_failure_tests {
    use super::*;
    use crate::cops::{CheckContext, Cop};
    use ruby_prism::ProgramNode;

    struct MalformedCorrectionCop;

    impl Cop for MalformedCorrectionCop {
        fn name(&self) -> &'static str {
            "Test/MalformedCorrection"
        }

        fn check_program(&self, _node: &ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
            vec![
                Offense::new(
                    self.name(),
                    "malformed correction",
                    Severity::Convention,
                    Location::new(1, 0, 1, 1),
                    ctx.filename,
                )
                .with_correction(Correction::replace(0, ctx.source.len() + 1, "x")),
            ]
        }
    }

    struct TogglingCorrectionCop;

    impl Cop for TogglingCorrectionCop {
        fn name(&self) -> &'static str {
            "Test/TogglingCorrection"
        }

        fn check_program(&self, _node: &ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
            let replacement = match ctx.source {
                "a" => "b",
                "b" => "a",
                _ => return Vec::new(),
            };
            vec![
                Offense::new(
                    self.name(),
                    "toggling correction",
                    Severity::Convention,
                    // Degenerate range keeps this synthetic offense outside the
                    // IgnoredNode compatibility filter on the next pass.
                    Location::new(1, 0, 1, 1),
                    ctx.filename,
                )
                .with_correction(Correction::replace(0, 1, replacement)),
            ]
        }
    }

    struct GrowingCorrectionCop;

    impl Cop for GrowingCorrectionCop {
        fn name(&self) -> &'static str {
            "Test/GrowingCorrection"
        }

        fn check_program(&self, _node: &ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
            vec![
                Offense::new(
                    self.name(),
                    "growing correction",
                    Severity::Convention,
                    Location::new(1, 0, 1, 1),
                    ctx.filename,
                )
                .with_correction(Correction::insert(ctx.source.len(), "x")),
            ]
        }
    }

    struct SyntaxBreakingCorrectionCop;

    impl Cop for SyntaxBreakingCorrectionCop {
        fn name(&self) -> &'static str {
            "Test/SyntaxBreakingCorrection"
        }

        fn check_program(&self, _node: &ProgramNode, ctx: &CheckContext) -> Vec<Offense> {
            if ctx.source != "value = 1" {
                return Vec::new();
            }
            vec![
                Offense::new(
                    self.name(),
                    "syntax-breaking correction",
                    Severity::Convention,
                    Location::new(1, 0, 1, 5),
                    ctx.filename,
                )
                .with_correction(Correction::replace(
                    0,
                    ctx.source.len(),
                    "value =",
                )),
            ]
        }
    }

    #[test]
    fn checked_source_api_reports_malformed_correction_and_preserves_input() {
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(MalformedCorrectionCop)];

        let error = check_and_correct_source_checked("x", "test.rb", &cops, 3.3).unwrap_err();

        assert!(matches!(
            error,
            Error::Correction(CorrectionError::InvalidRange {
                start: 0,
                end: 2,
                source_len: 1,
                ..
            })
        ));
        let legacy = check_and_correct_source("x", "test.rb", &cops, 3.3);
        assert_eq!(legacy.0, "x");
        assert_eq!(legacy.2, 0);
    }

    #[test]
    fn checked_source_api_reports_infinite_correction_loop() {
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(TogglingCorrectionCop)];

        let error = check_and_correct_source_checked("a", "test.rb", &cops, 3.3).unwrap_err();

        assert!(matches!(
            error,
            Error::InfiniteCorrectionLoop {
                filename,
                cop_names,
            } if filename == "test.rb" && cop_names == "Test/TogglingCorrection"
        ));
    }

    #[test]
    fn checked_source_api_reports_correction_iteration_limit() {
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(GrowingCorrectionCop)];

        let error = check_and_correct_source_checked("a", "test.rb", &cops, 3.3).unwrap_err();

        assert!(matches!(
            error,
            Error::CorrectionIterationLimit {
                filename,
                iterations: MAX_CORRECTION_ITERATIONS,
                cop_names,
            } if filename == "test.rb" && cop_names == "Test/GrowingCorrection"
        ));
    }

    #[test]
    fn checked_source_api_rejects_correction_that_breaks_syntax() {
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(SyntaxBreakingCorrectionCop)];

        let error =
            check_and_correct_source_checked("value = 1", "test.rb", &cops, 3.3).unwrap_err();

        assert!(matches!(
            error,
            Error::IntroducedSyntaxError { filename, .. } if filename == "test.rb"
        ));
    }

    #[test]
    fn file_api_leaves_original_bytes_unchanged_after_correction_failure() {
        let sequence = NEXT_CORRECTION_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ruby-fast-cop-malformed-correction-{}-{sequence}.rb",
            std::process::id()
        ));
        std::fs::write(&path, "x").unwrap();
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(MalformedCorrectionCop)];

        let result = check_and_correct_file_with_cops_report(
            &path,
            &Config::default(),
            &cops,
            AutocorrectMode::All,
        );

        assert!(matches!(result, Err(Error::Correction(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
        std::fs::remove_file(path).unwrap();
    }
}
