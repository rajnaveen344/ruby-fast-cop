use lexopt::prelude::{Long, Short, Value};
use ruby_fast_cop::offense::Severity;
use ruby_fast_cop::{
    AutocorrectMode, AutocorrectOptions, Config, ReportedOffense, build_cops_from_config_filtered,
    check_and_correct_file_with_cops_report_with_options,
    check_and_correct_source_bytes_with_cops_report_with_options, check_file_with_config_and_cops,
    find_unsupported_cops, registered_cop_names,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

std::thread_local! {
    static INSIDE_FILE_PANIC_BOUNDARY: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Emacs,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FailLevel {
    Autocorrect,
    Info,
    Refactor,
    Convention,
    Warning,
    Error,
    Fatal,
}

impl FailLevel {
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "a" | "autocorrect" => Some(Self::Autocorrect),
            "i" | "info" => Some(Self::Info),
            "r" | "refactor" => Some(Self::Refactor),
            "c" | "convention" => Some(Self::Convention),
            "w" | "warning" => Some(Self::Warning),
            "e" | "error" => Some(Self::Error),
            "f" | "fatal" => Some(Self::Fatal),
            _ => None,
        }
    }

    fn offense_fails(self, offense: &ReportedOffense) -> bool {
        if self == Self::Autocorrect {
            return offense.offense.correction.is_some();
        }
        !offense.corrected && severity_rank(offense.offense.severity) >= self.severity_rank()
    }

    fn severity_rank(self) -> u8 {
        match self {
            Self::Autocorrect | Self::Refactor => 1,
            Self::Info => 0,
            Self::Convention => 2,
            Self::Warning => 3,
            Self::Error => 4,
            Self::Fatal => 5,
        }
    }
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Info => 0,
        Severity::Refactor => 1,
        Severity::Convention => 2,
        Severity::Warning => 3,
        Severity::Error => 4,
        Severity::Fatal => 5,
    }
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
    target_files: usize,
    files_inspected: usize,
    files: Vec<FileReport>,
}

struct FileReport {
    path: PathBuf,
    offenses: Vec<ReportedOffense>,
}

type SelectedCops = Vec<Box<dyn ruby_fast_cop::cops::Cop>>;

struct RuntimeContext {
    config: Config,
    explicit_config: OnceLock<Config>,
    cops: SelectedCops,
}

impl RuntimeContext {
    fn config_for_explicit_file(&self) -> &Config {
        self.explicit_config
            .get_or_init(|| self.config.without_global_exclusions())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum RuntimeConfigKey {
    File(PathBuf),
    Default,
    ForcedDefault,
}

struct RuntimeContextCache<'a> {
    explicit_config: Option<PathBuf>,
    default_base: PathBuf,
    project_root: Option<PathBuf>,
    home_dir: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    force_default_config: bool,
    ignore_parent_exclusion: bool,
    pending_cops: Option<bool>,
    except: &'a [String],
    only: Option<&'a [String]>,
    only_enabled: bool,
    safe_only: bool,
    ignore_disable_comments: bool,
    ignore_unrecognized_cops: bool,
    show_warnings: bool,
    path_cache: HashMap<PathBuf, RuntimeConfigKey>,
    contexts: HashMap<RuntimeConfigKey, RuntimeContext>,
    warned_unsupported: HashSet<Vec<String>>,
}

impl<'a> RuntimeContextCache<'a> {
    fn new(
        explicit_config: Option<PathBuf>,
        force_default_config: bool,
        ignore_parent_exclusion: bool,
        pending_cops: Option<bool>,
        except: &'a [String],
        only: Option<&'a [String]>,
        only_enabled: bool,
        safe_only: bool,
        ignore_disable_comments: bool,
        ignore_unrecognized_cops: bool,
        show_warnings: bool,
    ) -> Self {
        let default_base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self {
            explicit_config,
            project_root: find_project_root(&default_base),
            home_dir: std::env::var_os("HOME").map(PathBuf::from),
            xdg_config_home: xdg_config_home(&default_base),
            default_base,
            force_default_config,
            ignore_parent_exclusion,
            pending_cops,
            except,
            only,
            only_enabled,
            safe_only,
            ignore_disable_comments,
            ignore_unrecognized_cops,
            show_warnings,
            path_cache: HashMap::new(),
            contexts: HashMap::new(),
            warned_unsupported: HashSet::new(),
        }
    }

    fn get(&mut self, target: &Path) -> Result<&RuntimeContext, String> {
        let key = self.key_for(target);
        if !self.contexts.contains_key(&key) {
            let context = self.load_context(&key)?;
            self.warn_for(&context.config);
            self.contexts.insert(key.clone(), context);
        }
        Ok(self.contexts.get(&key).expect("inserted runtime context"))
    }

    fn key_for(&mut self, target: &Path) -> RuntimeConfigKey {
        if self.force_default_config {
            return RuntimeConfigKey::ForcedDefault;
        }
        if let Some(path) = &self.explicit_config {
            let path = if path.is_absolute() {
                path.clone()
            } else {
                self.default_base.join(path)
            };
            return RuntimeConfigKey::File(path);
        }

        let start = if target.is_dir() {
            target.to_path_buf()
        } else {
            target
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf()
        };
        let start = if start.is_absolute() {
            start
        } else {
            self.default_base.join(start)
        };
        if let Some(key) = self.path_cache.get(&start) {
            return key.clone();
        }
        let key = find_config_file_from(
            &start,
            self.project_root.as_deref(),
            self.home_dir.as_deref(),
            self.xdg_config_home.as_deref(),
        )
        .map(RuntimeConfigKey::File)
        .unwrap_or(RuntimeConfigKey::Default);
        self.path_cache.insert(start, key.clone());
        key
    }

    fn load_context(&self, key: &RuntimeConfigKey) -> Result<RuntimeContext, String> {
        let mut config = match key {
            RuntimeConfigKey::File(path) => {
                let mut config = Config::load_from_file(path).map_err(|error| error.to_string())?;
                if self.explicit_config.is_none()
                    && !self.ignore_parent_exclusion
                    && let Some(parent) =
                        find_parent_exclusion_file(path, self.project_root.as_deref())
                {
                    config
                        .add_excludes_from_higher_level_file(&parent)
                        .map_err(|error| error.to_string())?;
                }
                config
            }
            RuntimeConfigKey::Default => {
                Config::load(&self.default_base).map_err(|error| error.to_string())?
            }
            RuntimeConfigKey::ForcedDefault => {
                Config::load_default(&self.default_base).map_err(|error| error.to_string())?
            }
        };
        if let Some(enabled) = self.pending_cops {
            config.all_cops.new_cops = Some(if enabled { "enable" } else { "disable" }.to_string());
        }
        let unrecognized = config.unrecognized_cop_names();
        if !unrecognized.is_empty() {
            let source = match key {
                RuntimeConfigKey::File(path) => path.display().to_string(),
                RuntimeConfigKey::Default | RuntimeConfigKey::ForcedDefault => {
                    "configuration".to_string()
                }
            };
            let messages = render_unrecognized_cops(&config, &unrecognized, &source);
            if !self.ignore_unrecognized_cops {
                return Err(messages.join("\n"));
            }
            eprintln!("The following cops or departments are not recognized and will be ignored:");
            for message in messages {
                eprintln!("{message}");
            }
            config.remove_cop_configs(&unrecognized);
        }
        config.set_runtime_ignore_disable_comments(self.ignore_disable_comments);
        config.set_runtime_except(self.except);

        let mut cops = if self.only_enabled {
            let mut cops = build_cops_from_config_filtered(&config, None, self.except);
            if let Some(selectors) = self.only {
                cops.retain(|cop| {
                    selectors.iter().any(|selector| {
                        cop.name() == selector
                            || cop
                                .name()
                                .strip_prefix(selector)
                                .is_some_and(|suffix| suffix.starts_with('/'))
                    })
                });
            }
            cops
        } else {
            build_cops_from_config_filtered(&config, self.only, self.except)
        };
        if self.safe_only {
            cops.retain(|cop| config.is_safe(cop.name()));
        }
        Ok(RuntimeContext {
            config,
            explicit_config: OnceLock::new(),
            cops,
        })
    }

    fn warn_for(&mut self, config: &Config) {
        if !self.show_warnings {
            return;
        }
        let mut unsupported = find_unsupported_cops(config);
        unsupported.sort();
        if unsupported.is_empty() || !self.warned_unsupported.insert(unsupported.clone()) {
            return;
        }
        eprintln!("Warning: The following cops are not yet supported by ruby-fast-cop:");
        for cop in unsupported {
            eprintln!("  - {cop}");
        }
        eprintln!();
    }
}

fn main() {
    let args = effective_arguments();

    // Parse arguments
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut config_path: Option<PathBuf> = None;
    let mut show_warnings = true;
    let mut fix_layout_requested = false;
    let mut safe_autocorrect_requested = false;
    let mut all_autocorrect_requested = false;
    let mut disable_uncorrectable = false;
    let mut editor_mode = false;
    let mut debug = false;
    let mut raise_cop_error = false;
    let mut format = OutputFormat::Emacs;
    let mut only: Option<Vec<String>> = None;
    let mut only_enabled = false;
    let mut except: Vec<String> = Vec::new();
    let mut stdin_path: Option<PathBuf> = None;
    let mut output_to_stderr = false;
    let mut fail_level = FailLevel::Refactor;
    let mut display_only_fail_level = false;
    let mut safe_only = false;
    let mut ignore_disable_comments = false;
    let mut ignore_unrecognized_cops = false;
    let mut pending_cops: Option<bool> = None;
    let mut force_default_config = false;
    let mut ignore_parent_exclusion = false;
    let mut force_exclusion = false;
    let mut only_recognized_file_types = false;
    let mut show_cops: Option<Vec<String>> = None;
    let mut show_cops_accepts_value = false;
    let mut show_docs_url: Option<Vec<String>> = None;
    let mut show_docs_url_accepts_value = false;

    let parser_args = args.into_iter().skip(1).map(std::ffi::OsString::from);
    let mut parser = lexopt::Parser::from_args(parser_args);
    loop {
        let argument = parser
            .next()
            .unwrap_or_else(|error| cli_error(error.to_string()));
        let Some(argument) = argument else {
            break;
        };
        if show_cops_accepts_value && !matches!(&argument, Value(_)) {
            show_cops_accepts_value = false;
        }
        if show_docs_url_accepts_value && !matches!(&argument, Value(_)) {
            show_docs_url_accepts_value = false;
        }
        match argument {
            Short('l') | Long("lint") => {
                if only.is_none() {
                    only_enabled = true;
                }
                only.get_or_insert_with(Vec::new).push("Lint".to_string());
            }
            Short('x') | Long("fix-layout") => {
                if only.is_none() {
                    only_enabled = true;
                }
                only.get_or_insert_with(Vec::new).push("Layout".to_string());
                fix_layout_requested = true;
            }
            Long("safe") => {
                safe_only = true;
            }
            Long("ignore-disable-comments") => {
                ignore_disable_comments = true;
            }
            Long("ignore-unrecognized-cops") => {
                ignore_unrecognized_cops = true;
            }
            Long("enable-pending-cops") => {
                pending_cops = Some(true);
            }
            Long("disable-pending-cops") => {
                pending_cops = Some(false);
            }
            Long("force-default-config") => {
                force_default_config = true;
            }
            Long("ignore-parent-exclusion") => {
                ignore_parent_exclusion = true;
            }
            Long("force-exclusion") => {
                force_exclusion = true;
            }
            Long("only-recognized-file-types") => {
                only_recognized_file_types = true;
            }
            Short('P') | Long("parallel") | Long("no-parallel") => {
                // Execution is deterministic and serial until the bounded
                // parallel runner lands; accepting either mode is behaviorally safe.
            }
            Short('c') | Long("config") => {
                config_path =
                    Some(PathBuf::from(parser.value().unwrap_or_else(|_| {
                        cli_error("Error: --config requires a path argument")
                    })));
            }
            Short('f') | Long("format") => {
                let value = parser
                    .value()
                    .unwrap_or_else(|_| cli_error("Error: --format requires a formatter argument"));
                let value = value.to_string_lossy();
                format = OutputFormat::parse(&value)
                    .unwrap_or_else(|| cli_error(format!("Unknown formatter: {value}")));
            }
            Long("only") => {
                let value = parser
                    .value()
                    .unwrap_or_else(|_| cli_error("Error: --only requires a cop list"));
                only = Some(parse_cop_list(&value.to_string_lossy()));
                only_enabled = false;
            }
            Long("except") => {
                let value = parser
                    .value()
                    .unwrap_or_else(|_| cli_error("Error: --except requires a cop list"));
                except = parse_cop_list(&value.to_string_lossy());
            }
            Short('a') | Long("autocorrect") | Long("auto-correct") => {
                safe_autocorrect_requested = true;
            }
            Long("safe-auto-correct") => {
                safe_autocorrect_requested = true;
            }
            Short('A') | Long("autocorrect-all") | Long("auto-correct-all") => {
                all_autocorrect_requested = true;
            }
            Long("disable-uncorrectable") => {
                disable_uncorrectable = true;
            }
            Short('s') | Long("stdin") => {
                stdin_path =
                    Some(PathBuf::from(parser.value().unwrap_or_else(|_| {
                        cli_error("Error: --stdin requires a path argument")
                    })));
            }
            Long("stderr") => {
                output_to_stderr = true;
            }
            Long("editor-mode") => {
                editor_mode = true;
            }
            Short('d') | Long("debug") => {
                debug = true;
            }
            Long("raise-cop-error") => {
                raise_cop_error = true;
            }
            Long("fail-level") => {
                let value = parser.value().unwrap_or_else(|_| {
                    cli_error("Error: --fail-level requires a severity argument")
                });
                let value = value.to_string_lossy();
                fail_level = FailLevel::parse(&value).unwrap_or_else(|| {
                    cli_error(format!("invalid argument: --fail-level {value}"))
                });
            }
            Long("display-only-fail-level-offenses") => {
                display_only_fail_level = true;
            }
            Long("no-warnings") => {
                show_warnings = false;
            }
            Long("list-cops") => {
                for name in registered_cop_names() {
                    println!("{}", name);
                }
                return;
            }
            Long("show-cops") => {
                let value = parser.optional_value();
                show_cops = Some(
                    value
                        .as_ref()
                        .map(|value| parse_cop_list(&value.to_string_lossy()))
                        .unwrap_or_default(),
                );
                show_cops_accepts_value = value.is_none();
            }
            Long("show-docs-url") => {
                let value = parser.optional_value();
                show_docs_url = Some(
                    value
                        .as_ref()
                        .map(|value| parse_cop_list(&value.to_string_lossy()))
                        .unwrap_or_default(),
                );
                show_docs_url_accepts_value = value.is_none();
            }
            Short('h') | Long("help") => {
                print_help();
                return;
            }
            Short('v') | Long("version") => {
                println!("ruby-fast-cop {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            Value(path) => {
                if show_cops_accepts_value {
                    show_cops = Some(parse_cop_list(&path.to_string_lossy()));
                    show_cops_accepts_value = false;
                } else if show_docs_url_accepts_value {
                    show_docs_url = Some(parse_cop_list(&path.to_string_lossy()));
                    show_docs_url_accepts_value = false;
                } else {
                    paths.push(PathBuf::from(path));
                }
            }
            Short(short) => {
                cli_error(format!("Unknown option: -{short}"));
            }
            Long(long) => {
                cli_error(format!("Unknown option: --{long}"));
            }
        }
    }

    if safe_autocorrect_requested && all_autocorrect_requested {
        cli_error("Error: Both safe and unsafe autocorrect options are specified, use only one.");
    }
    let autocorrect_mode = if all_autocorrect_requested {
        AutocorrectMode::All
    } else if safe_autocorrect_requested {
        AutocorrectMode::Safe
    } else if fix_layout_requested {
        AutocorrectMode::All
    } else {
        AutocorrectMode::None
    };
    if disable_uncorrectable && autocorrect_mode == AutocorrectMode::None {
        cli_error("--disable-uncorrectable can only be used together with --autocorrect.");
    }
    let autocorrect_options = AutocorrectOptions {
        mode: autocorrect_mode,
        disable_uncorrectable,
        editor_mode,
    };

    if only.is_some() && !except.is_empty() {
        cli_error("Error: --only and --except cannot be combined");
    }
    if stdin_path.is_some() && !paths.is_empty() {
        cli_error("-s/--stdin requires exactly one path, relative to the current directory");
    }
    if let Some(path) = stdin_path.as_mut()
        && path.is_relative()
        && let Ok(cwd) = std::env::current_dir()
    {
        *path = cwd.join(&*path);
    }
    if except
        .iter()
        .any(|selector| selector == "Lint/Syntax" || selector == "Syntax")
    {
        cli_error("Error: Syntax checking cannot be turned off.");
    }

    install_panic_hook(debug);

    // Default path if none specified
    if paths.is_empty() && stdin_path.is_none() {
        paths.push(PathBuf::from("."));
    }
    if stdin_path.is_none() {
        paths = expand_target_paths(paths);
    }

    let mut context_cache = RuntimeContextCache::new(
        config_path,
        force_default_config,
        ignore_parent_exclusion,
        pending_cops,
        &except,
        only.as_deref(),
        only_enabled,
        safe_only,
        ignore_disable_comments,
        ignore_unrecognized_cops,
        show_warnings,
    );
    if let Some(cops) = show_docs_url {
        print!("{}", render_docs_urls(&cops));
        return;
    }
    if let Some(selectors) = show_cops {
        let context = context_cache
            .get(Path::new("."))
            .unwrap_or_else(|error| cli_error(format!("Error loading config: {error}")));
        print!("{}", render_show_cops(&context.config, &selectors));
        return;
    }
    let mut stats = RunStats::default();
    let mut had_errors = false;

    let corrected_stdin = if let Some(path) = stdin_path.as_ref() {
        let mut source = Vec::new();
        if let Err(error) = std::io::stdin().read_to_end(&mut source) {
            cli_error(format!("Error reading stdin: {error}"));
        }
        let context = context_cache
            .get(path)
            .unwrap_or_else(|error| cli_error(format!("Error loading config: {error}")));
        stats.target_files = 1;
        match with_file_panic_boundary(path, raise_cop_error, || {
            check_and_correct_source_bytes_with_cops_report_with_options(
                &source,
                path,
                &context.config,
                &context.cops,
                autocorrect_options,
            )
        }) {
            Ok(report) => {
                stats.files_inspected = 1;
                stats.total_offenses = report.reported_offenses.len();
                stats.files.push(FileReport {
                    path: path.clone(),
                    offenses: report.reported_offenses,
                });
                Some(report.corrected_source)
            }
            Err(error) => {
                eprintln!("Error processing {}: {}", path.display(), error);
                had_errors = true;
                None
            }
        }
    } else {
        None
    };

    if stdin_path.is_none()
        && let Some(first_target) = paths.first()
    {
        context_cache
            .get(first_target)
            .unwrap_or_else(|error| cli_error(format!("Error loading config: {error}")));
    }

    for path in paths {
        if path.is_file() {
            let needs_recognition = only_recognized_file_types || force_exclusion;
            let (cwd_recognized, cwd_excluded) = if needs_recognition {
                let cwd_context = context_cache
                    .get(Path::new("."))
                    .unwrap_or_else(|error| cli_error(format!("Error loading config: {error}")));
                (
                    cwd_context.config.matches_all_cops_include(&path),
                    force_exclusion
                        && !ignore_parent_exclusion
                        && cwd_context.config.is_excluded(&path),
                )
            } else {
                (false, false)
            };
            let context = context_cache
                .get(&path)
                .unwrap_or_else(|error| cli_error(format!("Error loading config: {error}")));
            let recognized =
                !needs_recognition || cwd_recognized || context.config.has_ruby_shebang(&path);
            let excluded = cwd_excluded
                || (force_exclusion
                    && ignore_parent_exclusion
                    && context.config.is_excluded(&path));
            if recognized
                && !excluded
                && let Err(error) = with_file_panic_boundary(&path, raise_cop_error, || {
                    process_file(
                        &path,
                        context.config_for_explicit_file(),
                        &context.cops,
                        autocorrect_options,
                        &mut stats,
                    )
                })
            {
                eprintln!("Error processing {}: {}", path.display(), error);
                had_errors = true;
            }
        } else if path.is_dir() {
            match walkdir(&path) {
                Ok(entries) => {
                    for entry in entries {
                        let context = context_cache.get(&entry).unwrap_or_else(|error| {
                            cli_error(format!("Error loading config: {error}"))
                        });
                        if context.config.should_inspect_file(&entry)
                            && let Err(error) =
                                with_file_panic_boundary(&entry, raise_cop_error, || {
                                    process_file(
                                        &entry,
                                        &context.config,
                                        &context.cops,
                                        autocorrect_options,
                                        &mut stats,
                                    )
                                })
                        {
                            eprintln!("Error processing {}: {}", entry.display(), error);
                            had_errors = true;
                        }
                    }
                }
                Err(error) => {
                    eprintln!("Error reading {}: {}", path.display(), error);
                    had_errors = true;
                }
            }
        } else if !path.exists() {
            eprintln!("Error: No such file or directory: {}", path.display());
            had_errors = true;
        }
    }

    let failed_at_level = stats
        .files
        .iter()
        .flat_map(|file| &file.offenses)
        .any(|offense| fail_level.offense_fails(offense));
    if display_only_fail_level {
        for file in &mut stats.files {
            file.offenses
                .retain(|offense| fail_level.offense_fails(offense));
        }
        stats.total_offenses = stats.files.iter().map(|file| file.offenses.len()).sum();
    }

    let rendered = render_results(format, &stats);
    if output_to_stderr {
        std::io::stderr().write_all(&rendered).unwrap();
    } else {
        std::io::stdout().write_all(&rendered).unwrap();
    }
    if format != OutputFormat::Json
        && autocorrect_mode != AutocorrectMode::None
        && let Some(corrected_source) = corrected_stdin
    {
        if output_to_stderr {
            eprintln!("====================");
        } else {
            println!("====================");
        }
        std::io::stdout().write_all(&corrected_source).unwrap();
    }

    if had_errors {
        std::process::exit(2);
    } else if failed_at_level {
        std::process::exit(1);
    }
}

fn effective_arguments() -> Vec<String> {
    let mut command_line = std::env::args();
    let program = command_line
        .next()
        .unwrap_or_else(|| "ruby-fast-cop".to_string());
    let mut args = vec![program];

    let options_path = std::path::Path::new(".rubocop");
    if options_path.is_file() {
        let contents = std::fs::read_to_string(options_path)
            .unwrap_or_else(|error| cli_error(format!("Error reading .rubocop: {error}")));
        let file_args = shell_words::split(&contents)
            .unwrap_or_else(|error| cli_error(format!("Error parsing .rubocop: {error}")));
        args.extend(file_args);
    }

    if let Ok(contents) = std::env::var("RUBOCOP_OPTS")
        && !contents.is_empty()
    {
        let env_args = shell_words::split(&contents)
            .unwrap_or_else(|error| cli_error(format!("Error parsing RUBOCOP_OPTS: {error}")));
        args.extend(env_args);
    }

    args.extend(command_line);
    args
}

fn process_file(
    path: &PathBuf,
    config: &Config,
    cops: &[Box<dyn ruby_fast_cop::cops::Cop>],
    autocorrect_options: AutocorrectOptions,
    stats: &mut RunStats,
) -> ruby_fast_cop::Result<()> {
    if config.is_excluded(path) {
        return Ok(());
    }
    stats.target_files += 1;

    if autocorrect_options.mode != AutocorrectMode::None {
        let report = check_and_correct_file_with_cops_report_with_options(
            path,
            config,
            cops,
            autocorrect_options,
        )?;
        stats.files_inspected += 1;
        stats.total_offenses += report.reported_offenses.len();
        stats.files.push(FileReport {
            path: path.clone(),
            offenses: report.reported_offenses,
        });
    } else {
        let offenses = check_file_with_config_and_cops(path, config, cops)?;
        stats.files_inspected += 1;
        stats.total_offenses += offenses.len();
        stats.files.push(FileReport {
            path: path.clone(),
            offenses: offenses
                .into_iter()
                .map(|offense| ReportedOffense {
                    offense,
                    corrected: false,
                    corrected_with_todo: false,
                })
                .collect(),
        });
    }
    Ok(())
}

struct FilePanicBoundaryGuard {
    previous: bool,
}

impl FilePanicBoundaryGuard {
    fn enter() -> Self {
        let previous = INSIDE_FILE_PANIC_BOUNDARY.with(|inside| inside.replace(true));
        Self { previous }
    }
}

impl Drop for FilePanicBoundaryGuard {
    fn drop(&mut self) {
        INSIDE_FILE_PANIC_BOUNDARY.with(|inside| inside.set(self.previous));
    }
}

fn install_panic_hook(debug: bool) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let inside_file = INSIDE_FILE_PANIC_BOUNDARY.with(Cell::get);
        if !inside_file {
            default_hook(info);
        } else if debug {
            eprintln!("{info}");
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
        }
    }));
}

fn with_file_panic_boundary<T>(
    path: &Path,
    raise_cop_error: bool,
    operation: impl FnOnce() -> ruby_fast_cop::Result<T>,
) -> Result<T, String> {
    if raise_cop_error {
        return operation().map_err(|error| error.to_string());
    }

    let guard = FilePanicBoundaryGuard::enter();
    let result = catch_unwind(AssertUnwindSafe(operation));
    drop(guard);
    match result {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(payload) => {
            let message = if let Some(message) = payload.downcast_ref::<&str>() {
                (*message).to_string()
            } else if let Some(message) = payload.downcast_ref::<String>() {
                message.clone()
            } else {
                "non-string panic payload".to_string()
            };
            Err(format!(
                "An internal error occurred while inspecting {}: {message}\n\
                 Run with -d for a complete backtrace or --raise-cop-error to propagate the panic.",
                path.display()
            ))
        }
    }
}

fn cli_error(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(2);
}

fn parse_cop_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn render_unrecognized_cops(config: &Config, names: &[String], source: &str) -> Vec<String> {
    let mut known = registered_cop_names()
        .into_iter()
        .map(str::to_string)
        .chain(config.get_unsupported_cops().into_iter().cloned())
        .collect::<Vec<_>>();
    let departments = known
        .iter()
        .filter_map(|name| {
            name.rsplit_once('/')
                .map(|(department, _)| department.to_string())
        })
        .collect::<Vec<_>>();
    known.extend(departments.iter().cloned());
    known.sort();
    known.dedup();

    names
        .iter()
        .map(|name| {
            let mut message = format!("unrecognized cop or department {name} found in {source}");
            let suggestions = similar_config_names(name, &known);
            if !suggestions.is_empty() {
                message.push_str(&format!("\nDid you mean `{}`?", suggestions.join("`, `")));
            } else {
                let nested = departments
                    .iter()
                    .filter(|department| department.starts_with(&format!("{name}/")))
                    .cloned()
                    .collect::<Vec<_>>();
                if !nested.is_empty() {
                    message.push_str(&format!(
                        "\n{name} is not a department. Use `{}`.",
                        nested.join("`, `")
                    ));
                }
            }
            message
        })
        .collect()
}

fn similar_config_names(target: &str, candidates: &[String]) -> Vec<String> {
    let target_lower = target.to_lowercase();
    let jaro_threshold = if target_lower.chars().count() > 3 {
        0.834
    } else {
        0.77
    };
    let mut candidates = candidates
        .iter()
        .filter_map(|candidate| {
            let normalized = candidate.to_lowercase().replace('@', "");
            let score = jaro_winkler_distance(&normalized, &target_lower);
            (candidate != target && score >= jaro_threshold)
                .then_some((score, normalized, candidate))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| left.0.total_cmp(&right.0));
    candidates.reverse();

    let edit_threshold = target_lower.chars().count().div_ceil(4);
    let mut corrections = candidates
        .iter()
        .filter(|(_, normalized, _)| {
            ruby_fast_cop::helpers::variable_force::levenshtein(normalized, &target_lower)
                <= edit_threshold
        })
        .map(|(_, _, candidate)| (*candidate).clone())
        .collect::<Vec<_>>();
    if corrections.is_empty()
        && let Some((_, _, candidate)) = candidates.iter().find(|(_, normalized, _)| {
            let shorter = normalized.chars().count().min(target_lower.chars().count());
            ruby_fast_cop::helpers::variable_force::levenshtein(normalized, &target_lower) < shorter
        })
    {
        corrections.push((*candidate).clone());
    }
    corrections
}

fn jaro_winkler_distance(left: &str, right: &str) -> f64 {
    let mut left = left.chars().collect::<Vec<_>>();
    let mut right = right.chars().collect::<Vec<_>>();
    if left.len() > right.len() {
        std::mem::swap(&mut left, &mut right);
    }
    if left.is_empty() || right.is_empty() {
        return if left == right { 1.0 } else { 0.0 };
    }

    let range = right.len().saturating_div(2).saturating_sub(1);
    let mut left_matches = vec![false; left.len()];
    let mut right_matches = vec![false; right.len()];
    let mut matches = 0usize;
    for (index, character) in left.iter().enumerate() {
        let start = index.saturating_sub(range);
        let end = (index + range).min(right.len() - 1);
        if let Some(match_index) =
            (start..=end).find(|&other| !right_matches[other] && *character == right[other])
        {
            left_matches[index] = true;
            right_matches[match_index] = true;
            matches += 1;
        }
    }
    if matches == 0 {
        return 0.0;
    }

    let left_order = left
        .iter()
        .zip(&left_matches)
        .filter_map(|(character, matched)| matched.then_some(character));
    let right_order = right
        .iter()
        .zip(&right_matches)
        .filter_map(|(character, matched)| matched.then_some(character));
    let transpositions = left_order
        .zip(right_order)
        .filter(|(left, right)| left != right)
        .count()
        / 2;
    let matches = matches as f64;
    let jaro = (matches / left.len() as f64
        + matches / right.len() as f64
        + (matches - transpositions as f64) / matches)
        / 3.0;
    if jaro <= 0.7 {
        return jaro;
    }

    let prefix = left
        .iter()
        .zip(&right)
        .take(4)
        .take_while(|(left, right)| left == right)
        .count();
    jaro + prefix as f64 * 0.1 * (1.0 - jaro)
}

fn expand_target_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut expanded = Vec::new();
    for path in paths {
        let pattern = path.to_string_lossy();
        if pattern.contains('*') {
            let Ok(matches) = glob::glob(&pattern) else {
                continue;
            };
            let mut matched_files: Vec<_> = matches
                .filter_map(Result::ok)
                .filter(|matched| !matched.is_dir())
                .collect();
            matched_files.sort();
            expanded.extend(matched_files);
        } else {
            expanded.push(path);
        }
    }

    let mut seen = HashSet::new();
    expanded.retain(|path| {
        let identity = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        seen.insert(identity)
    });
    expanded
}

fn render_results(format: OutputFormat, stats: &RunStats) -> Vec<u8> {
    let mut output = Vec::new();
    match format {
        OutputFormat::Emacs => {
            for file in &stats.files {
                for reported in &file.offenses {
                    let offense = &reported.offense;
                    let marker = if reported.corrected_with_todo {
                        "[Todo] "
                    } else if reported.corrected {
                        "[Corrected] "
                    } else if offense.correction.is_some() {
                        "[Correctable] "
                    } else {
                        ""
                    };
                    writeln!(
                        output,
                        "{}:{}:{}: {}: {}{}: {}",
                        offense.filename,
                        offense.location.line,
                        offense.location.column + 1,
                        offense.severity,
                        marker,
                        offense.cop_name,
                        offense.message.replace('\n', " ")
                    )
                    .unwrap();
                }
            }
        }
        OutputFormat::Json => write_json_results(&mut output, stats),
    }
    output
}

fn write_json_results(output: &mut Vec<u8>, stats: &RunStats) {
    write!(
        output,
        "{{\"metadata\":{{\"rubocop_version\":\"1.85.0\",\"ruby_engine\":\"ruby-fast-cop\",\"ruby_version\":\"unknown\",\"ruby_patchlevel\":\"0\",\"ruby_platform\":\"{}-{}\"}},\"files\":[",
        json_escape(std::env::consts::ARCH),
        json_escape(std::env::consts::OS)
    )
    .unwrap();
    let mut first_file = true;
    for file in &stats.files {
        if !first_file {
            write!(output, ",").unwrap();
        }
        first_file = false;
        write!(
            output,
            "{{\"path\":\"{}\",\"offenses\":[",
            json_escape(&smart_path(&file.path))
        )
        .unwrap();
        let mut first_offense = true;
        for reported in &file.offenses {
            let offense = &reported.offense;
            if !first_offense {
                write!(output, ",").unwrap();
            }
            first_offense = false;
            write!(
                output,
                "{{\"severity\":\"{}\",\"message\":\"{}\",\"cop_name\":\"{}\",\"corrected\":{},\"correctable\":{},\"location\":{{\"start_line\":{},\"start_column\":{},\"last_line\":{},\"last_column\":{},\"length\":{},\"line\":{},\"column\":{}}}}}",
                offense.severity.name(),
                json_escape(&offense.message),
                json_escape(&offense.cop_name),
                reported.corrected,
                offense.correction.is_some(),
                offense.location.line,
                offense.location.column + 1,
                offense.location.last_line,
                offense.location.last_column.max(1),
                offense.location.length,
                offense.location.line,
                offense.location.column + 1
            )
            .unwrap();
        }
        write!(output, "]}}").unwrap();
    }
    write!(
        output,
        "],\"summary\":{{\"offense_count\":{},\"target_file_count\":{},\"inspected_file_count\":{}}}}}",
        stats.total_offenses, stats.target_files, stats.files_inspected
    )
    .unwrap();
}

fn smart_path(path: &std::path::Path) -> String {
    if let Ok(cwd) = std::env::current_dir()
        && let Ok(relative) = path.strip_prefix(cwd)
    {
        return relative.to_string_lossy().into_owned();
    }
    path.strip_prefix(".")
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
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

fn find_config_file_from(
    start: &Path,
    project_root: Option<&Path>,
    home_dir: Option<&Path>,
    xdg_config_home: Option<&Path>,
) -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    let mut current = if start.is_absolute() {
        start.to_path_buf()
    } else {
        cwd.join(start)
    };

    loop {
        let config_path = current.join(".rubocop.yml");
        if config_path.exists() {
            return Some(config_path);
        }

        if project_root.is_some_and(|root| current == root) {
            break;
        }
        if !current.pop() {
            break;
        }
    }

    if let Some(root) = project_root {
        for path in [
            root.join(".config").join(".rubocop.yml"),
            root.join(".config").join("rubocop").join("config.yml"),
        ] {
            if path.exists() {
                return Some(path);
            }
        }
    }

    if let Some(home) = home_dir {
        let path = home.join(".rubocop.yml");
        if path.exists() {
            return Some(path);
        }
    }

    if let Some(home) = xdg_config_home {
        let path = home.join("rubocop").join("config.yml");
        if path.exists() {
            return Some(path);
        }
    }

    None
}

fn find_project_root(cwd: &Path) -> Option<PathBuf> {
    find_last_file_upwards(cwd, "Gemfile")
        .or_else(|| find_last_file_upwards(cwd, "gems.rb"))
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

fn find_last_file_upwards(start: &Path, filename: &str) -> Option<PathBuf> {
    let mut current = start.to_path_buf();
    let mut last = None;
    loop {
        let candidate = current.join(filename);
        if candidate.exists() {
            last = Some(candidate);
        }
        if !current.pop() {
            break;
        }
    }
    last
}

fn find_parent_exclusion_file(config_path: &Path, project_root: Option<&Path>) -> Option<PathBuf> {
    let mut current = config_path.parent()?.to_path_buf();
    let mut highest = None;
    loop {
        let candidate = current.join(".rubocop.yml");
        if candidate.exists() {
            highest = Some(candidate);
        }
        if project_root.is_some_and(|root| current == root) {
            break;
        }
        if !current.pop() {
            break;
        }
    }
    highest.filter(|path| path != config_path)
}

fn xdg_config_home(cwd: &Path) -> Option<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(value) => {
            let path = PathBuf::from(value);
            Some(if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            })
        }
        None => std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join(".config")),
    }
}

fn render_show_cops(config: &Config, selectors: &[String]) -> String {
    let show_all = selectors.is_empty();
    let mut departments: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for name in registered_cop_names() {
        if !show_all
            && !selectors
                .iter()
                .any(|selector| show_cop_matches(selector, name))
        {
            continue;
        }
        let department = name.split('/').next().unwrap_or(name);
        departments.entry(department).or_default().push(name);
    }

    let mut output = String::new();
    if show_all {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        output.push_str(&format!(
            "# Available cops ({}) + config for {}: \n",
            registered_cop_names().len(),
            cwd.display()
        ));
    }
    for (department, mut names) in departments {
        names.sort_unstable();
        if show_all {
            output.push_str(&format!("# Department '{department}' ({}):\n", names.len()));
        }
        for name in names {
            output.push_str(name);
            output.push_str(":\n");
            if let Some(mapping) = config.effective_cop_config(name) {
                let yaml =
                    ruby_fast_cop::config::to_psych_yaml(&serde_yaml::Value::Mapping(mapping))
                        .expect("effective cop config is YAML-serializable");
                for line in yaml.lines().filter(|line| *line != "---") {
                    output.push_str("  ");
                    output.push_str(line);
                    output.push('\n');
                }
            }
            output.push('\n');
        }
    }
    output
}

fn show_cop_matches(selector: &str, cop_name: &str) -> bool {
    if !selector.contains('*') {
        return selector == cop_name;
    }
    glob::Pattern::new(selector).is_ok_and(|pattern| {
        pattern.matches_with(
            cop_name,
            glob::MatchOptions {
                case_sensitive: true,
                require_literal_separator: true,
                require_literal_leading_dot: false,
            },
        )
    })
}

fn render_docs_urls(cops: &[String]) -> String {
    const BASE_URL: &str = "https://docs.rubocop.org/rubocop";
    if cops.is_empty() {
        return format!("{BASE_URL}\n\n");
    }

    let registered: HashSet<_> = registered_cop_names().iter().copied().collect();
    let mut output = String::new();
    for cop in cops {
        if !registered.contains(cop.as_str()) {
            continue;
        }
        let Some((department, _)) = cop.split_once('/') else {
            continue;
        };
        let department = department.to_ascii_lowercase();
        let anchor = cop
            .chars()
            .filter(|character| *character != '/')
            .flat_map(char::to_lowercase)
            .collect::<String>();
        output.push_str(&format!("{BASE_URL}/cops_{department}.html#{anchor}\n"));
    }
    if !output.is_empty() {
        output.push('\n');
    }
    output
}

fn print_help() {
    print!(
        r#"ruby-fast-cop - A fast Ruby linter written in Rust

USAGE:
    ruby-fast-cop [OPTIONS] [FILES/DIRS...]

OPTIONS:
    -l, --lint                 Run only lint cops
    -x, --fix-layout           Run only layout cops, with autocorrect on
    --safe                     Run only cops marked Safe
    --ignore-disable-comments  Report manually disabled offenses
    --ignore-unrecognized-cops Ignore unknown config cops/departments with warnings
    --enable-pending-cops      Run pending cops
    --disable-pending-cops     Do not run pending cops
    -a, --autocorrect          Autocorrect offenses (safe corrections only)
    -A, --autocorrect-all      Autocorrect offenses (safe and unsafe)
    --disable-uncorrectable    Add rubocop:todo for uncorrectable offenses
    -c, --config <PATH>        Use specified config file instead of .rubocop.yml
    --force-default-config     Use RuboCop defaults and ignore configuration files
    --force-exclusion          Exclude explicit files matching AllCops/Exclude
    --ignore-parent-exclusion  Do not inherit parent AllCops/Exclude
    --only-recognized-file-types
                               Restrict explicit files to recognized Ruby file types
    -f, --format <FORMAT>      Output format: emacs, json
    -s, --stdin <PATH>         Read source from stdin; PATH drives config and reports
    --stderr                   Write diagnostics to stderr (corrected stdin stays stdout)
    --editor-mode              Optimize editor/stdin integration
    -d, --debug                Display complete backtraces for internal errors
    --raise-cop-error          Propagate cop panics with their cause and location
    --fail-level <SEVERITY>    Minimum severity for exit 1 (A/I/R/C/W/E/F)
    --display-only-fail-level-offenses
                               Only display offenses that meet --fail-level
    --only <COPS>              Run only comma-separated cops/departments
    --except <COPS>            Exclude comma-separated cops/departments
    --list-cops                Print implemented cop names and exit
    --show-cops [COPS]         Show effective config for selected cops or all cops
    --show-docs-url [COPS]     Display documentation URLs for selected cops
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
    All 606 RuboCop v1.85.0 user-facing cops are implemented.
    Run --list-cops to print their names.

Unsupported cops in your config will be listed as warnings.
"#
    );
}

/// Simple recursive directory walker
fn walkdir(path: &std::path::Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut visited = HashSet::new();
    walkdir_inner(path, &mut visited, &mut files)?;
    files.sort();
    Ok(files)
}

fn walkdir_inner(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    let canonical = std::fs::canonicalize(path)?;
    if !visited.insert(canonical) {
        return Ok(());
    }
    for entry in std::fs::read_dir(path)? {
        let path = entry?.path();
        if path.is_dir() {
            walkdir_inner(&path, visited, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::with_file_panic_boundary;
    use ruby_fast_cop::cops::{CheckContext, Cop};
    use ruby_fast_cop::offense::Offense;
    use std::path::Path;

    struct PanickingCop;

    impl Cop for PanickingCop {
        fn name(&self) -> &'static str {
            "Internal/PanickingCop"
        }

        fn check_call(&self, _node: &ruby_prism::CallNode, _ctx: &CheckContext) -> Vec<Offense> {
            panic!("cop callback exploded")
        }
    }

    fn run_panicking_cop() -> ruby_fast_cop::Result<()> {
        let cops: Vec<Box<dyn Cop>> = vec![Box::new(PanickingCop)];
        let _ = ruby_fast_cop::check_source_with_cops("puts 1\n", "example.rb", &cops);
        Ok(())
    }

    #[test]
    fn file_panic_boundary_reports_payload_and_preserves_process() {
        let error = with_file_panic_boundary(Path::new("example.rb"), false, run_panicking_cop)
            .unwrap_err();
        assert!(error.contains("while inspecting example.rb"));
        assert!(error.contains("cop callback exploded"));
        assert!(error.contains("--raise-cop-error"));

        let value = with_file_panic_boundary(Path::new("next.rb"), false, || Ok(42)).unwrap();
        assert_eq!(value, 42);
    }

    #[test]
    fn raise_cop_error_bypasses_file_panic_boundary() {
        let panic = std::panic::catch_unwind(|| {
            let _ = with_file_panic_boundary(Path::new("example.rb"), true, run_panicking_cop);
        });
        assert!(panic.is_err());
    }
}
