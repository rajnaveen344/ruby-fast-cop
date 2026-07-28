//! Configuration file parsing for .rubocop.yml
//!
//! Supports:
//! - Reading .rubocop.yml files
//! - inherit_from for files and gems
//! - Per-cop configuration (Enabled, Exclude, custom options)
//! - Global AllCops configuration

use globset::{Glob, GlobMatcher};
use ruby_prism::{Node, Visit};
use serde::{Deserialize, Deserializer};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

const DEFAULT_ALL_COPS_INCLUDE: &[&str] = &[
    "**/*.rb",
    "**/*.arb",
    "**/*.axlsx",
    "**/*.builder",
    "**/*.fcgi",
    "**/*.gemfile",
    "**/*.gemspec",
    "**/*.god",
    "**/*.jb",
    "**/*.jbuilder",
    "**/*.mspec",
    "**/*.opal",
    "**/*.pluginspec",
    "**/*.podspec",
    "**/*.rabl",
    "**/*.rake",
    "**/*.rbuild",
    "**/*.rbw",
    "**/*.rbx",
    "**/*.ru",
    "**/*.ruby",
    "**/*.schema",
    "**/*.spec",
    "**/*.thor",
    "**/*.watchr",
    "**/.irbrc",
    "**/.pryrc",
    "**/.simplecov",
    "**/buildfile",
    "**/Appraisals",
    "**/Berksfile",
    "**/Brewfile",
    "**/Buildfile",
    "**/Capfile",
    "**/Cheffile",
    "**/Dangerfile",
    "**/Deliverfile",
    "**/Fastfile",
    "**/*Fastfile",
    "**/Gemfile",
    "**/Guardfile",
    "**/Jarfile",
    "**/Mavenfile",
    "**/Podfile",
    "**/Puppetfile",
    "**/Rakefile",
    "**/rakefile",
    "**/Schemafile",
    "**/Snapfile",
    "**/Steepfile",
    "**/Thorfile",
    "**/Vagabondfile",
    "**/Vagrantfile",
];

const DEFAULT_ALL_COPS_EXCLUDE: &[&str] =
    &["node_modules/**/*", "tmp/**/*", "vendor/**/*", ".git/**/*"];
const DEFAULT_RUBY_INTERPRETERS: &[&str] = &["ruby", "macruby", "rake", "jruby", "rbx"];

const DEFAULT_TARGET_RUBY_VERSION: f64 = 2.7;
const SUPPORTED_TARGET_RUBY_VERSIONS: &[f64] = &[
    2.0, 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7, 3.0, 3.1, 3.2, 3.3, 3.4, 4.0, 4.1,
];

/// Main configuration structure
#[derive(Debug, Default, Clone)]
pub struct Config {
    /// Global configuration from AllCops
    pub all_cops: AllCopsConfig,
    /// Per-cop configuration
    pub cops: HashMap<String, CopConfig>,
    /// Cops that were requested but are not implemented
    pub unsupported_cops: HashSet<String>,
    /// RuboCop gem version from the active bundle, when available.
    pub rubocop_version: Option<(u32, u32, u32)>,
    /// Target Ruby versions recognized by that RuboCop release.
    supported_target_ruby_versions: Option<Vec<f64>>,
    /// CLI `--except` selectors for the current run. Runtime-only: never loaded
    /// from or written to RuboCop configuration.
    runtime_except: HashSet<String>,
    /// Runtime target-selection override for explicit CLI file arguments.
    runtime_ignore_global_exclusions: bool,
    /// CLI `--ignore-disable-comments`; runtime-only and never inherited.
    runtime_ignore_disable_comments: bool,
    /// Base directory for resolving relative paths
    base_dir: PathBuf,
    /// Effective root inheritance mode. Presence matters because its merge and
    /// override keys recursively inherit independently.
    inherit_mode: Option<InheritMode>,
    /// RuboCop resolves inherited top-level mappings in YAML insertion order.
    /// Keep the resolved order because `inherit_mode` affects only mappings
    /// visited after it.
    top_level_order: Vec<String>,
    /// Compiled path patterns are immutable and expensive to rebuild for each
    /// reported offense. Config clones share this invocation-local cache.
    pattern_cache: Arc<Mutex<HashMap<String, Option<Arc<CompiledPattern>>>>>,
}

#[derive(Debug)]
struct CompiledPattern {
    matcher: GlobMatcher,
    root_matcher: Option<GlobMatcher>,
    normalized_matcher: Option<GlobMatcher>,
}

fn compile_pattern(pattern: &str) -> Option<Arc<CompiledPattern>> {
    let matcher = Glob::new(pattern).ok()?.compile_matcher();
    let root_matcher = pattern
        .strip_prefix("**/")
        .and_then(|pattern| Glob::new(pattern).ok())
        .map(|glob| glob.compile_matcher());
    let normalized = pattern.trim_start_matches("./");
    let normalized_matcher = (normalized != pattern)
        .then(|| Glob::new(normalized).ok())
        .flatten()
        .map(|glob| glob.compile_matcher());
    Some(Arc::new(CompiledPattern {
        matcher,
        root_matcher,
        normalized_matcher,
    }))
}

/// AllCops configuration
#[derive(Debug, Default, Clone)]
pub struct AllCopsConfig {
    /// Files/patterns to include globally
    pub include: Vec<String>,
    /// Whether Include was explicitly present, including an empty array.
    include_present: bool,
    /// Files/patterns to exclude globally
    pub exclude: Vec<String>,
    /// Whether Exclude was explicitly present, including an empty array.
    exclude_present: bool,
    /// Interpreter names recognized in extensionless Ruby shebang files.
    pub ruby_interpreters: Vec<String>,
    /// Whether RubyInterpreters was explicitly present, including an empty array.
    ruby_interpreters_present: bool,
    /// Target Ruby version
    pub target_ruby_version: Option<f64>,
    /// Whether to use cache
    pub use_cache: Option<bool>,
    /// Root directory that owns RuboCop's `rubocop_cache` directory.
    pub cache_root_directory: Option<String>,
    /// New cops behavior
    pub new_cops: Option<String>,
    /// Whether all cops are opt-in unless explicitly enabled.
    pub disabled_by_default: Option<bool>,
    /// Whether all default cops are opt-out unless explicitly disabled.
    pub enabled_by_default: Option<bool>,
    /// Whether cops should treat ActiveSupport extension methods as available.
    pub active_support_extensions_enabled: Option<bool>,
    /// Section-local inheritance mode, which outranks the root mode.
    inherit_mode: Option<InheritMode>,
}

/// Per-cop configuration
#[derive(Debug, Default, Clone)]
pub struct CopConfig {
    /// Whether the cop is enabled
    pub enabled: Option<bool>,
    /// Whether `Enabled` came from a real config file, not bundled defaults.
    pub enabled_configured: bool,
    /// Whether the cop was configured as `Enabled: pending`.
    pub enabled_pending: bool,
    /// Files/patterns to exclude for this cop
    pub exclude: Vec<String>,
    /// Whether this config explicitly contains an Exclude key, including `[]`.
    exclude_present: bool,
    /// Files/patterns to include for this cop
    pub include: Vec<String>,
    /// Whether this config explicitly contains an Include key, including `[]`.
    include_present: bool,
    /// Severity override
    pub severity: Option<String>,
    /// Style enforcement (for style cops)
    pub enforced_style: Option<String>,
    /// Max value (for metrics cops)
    pub max: Option<usize>,
    /// Allow safe assignment (for Lint/AssignmentInCondition)
    pub allow_safe_assignment: Option<bool>,
    /// Count comments (for metrics cops)
    pub count_comments: Option<bool>,
    /// All raw options for custom processing
    pub raw: HashMap<String, serde_yaml::Value>,
    /// Settings originating in user/inherited config rather than RuboCop defaults.
    configured_keys: HashSet<String>,
    /// Per-cop inheritance mode for array settings.
    inherit_mode: Option<InheritMode>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
struct InheritMode {
    #[serde(default, deserialize_with = "deserialize_optional_string_or_vec")]
    merge: Option<Vec<String>>,
    #[serde(rename = "override")]
    #[serde(default, deserialize_with = "deserialize_optional_string_or_vec")]
    override_: Option<Vec<String>>,
}

/// Raw YAML structure for parsing
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct RawConfig {
    #[serde(skip)]
    top_level_order: Vec<String>,
    inherit_from: Option<InheritFrom>,
    inherit_mode: Option<InheritMode>,
    /// inherit_gem is RuboCop's way to inherit from gems
    /// Format: { "gem-name": ["config/default.yml"] } or { "gem-name": "config/default.yml" }
    inherit_gem: Option<serde_yaml::Mapping>,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    require: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    plugins: Vec<String>,
    #[serde(rename = "AllCops")]
    all_cops: Option<RawAllCops>,
    #[serde(flatten)]
    cops: HashMap<String, serde_yaml::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum InheritFrom {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum GemConfigPaths {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct RawAllCops {
    #[serde(rename = "inherit_mode")]
    inherit_mode: Option<InheritMode>,
    #[serde(
        rename = "Include",
        default,
        deserialize_with = "deserialize_optional_string_or_vec"
    )]
    include: Option<Vec<String>>,
    #[serde(
        rename = "Exclude",
        default,
        deserialize_with = "deserialize_optional_string_or_vec"
    )]
    exclude: Option<Vec<String>>,
    #[serde(
        rename = "RubyInterpreters",
        default,
        deserialize_with = "deserialize_optional_string_or_vec"
    )]
    ruby_interpreters: Option<Vec<String>>,
    #[serde(
        rename = "TargetRubyVersion",
        default,
        deserialize_with = "deserialize_optional_f64"
    )]
    target_ruby_version: Option<f64>,
    #[serde(rename = "UseCache")]
    use_cache: Option<bool>,
    #[serde(rename = "CacheRootDirectory")]
    cache_root_directory: Option<String>,
    #[serde(rename = "NewCops")]
    new_cops: Option<String>,
    #[serde(rename = "DisabledByDefault")]
    disabled_by_default: Option<bool>,
    #[serde(rename = "EnabledByDefault")]
    enabled_by_default: Option<bool>,
    #[serde(rename = "ActiveSupportExtensionsEnabled")]
    active_support_extensions_enabled: Option<bool>,
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrVec {
        String(String),
        Vec(Vec<String>),
    }

    match StringOrVec::deserialize(deserializer)? {
        StringOrVec::String(s) => Ok(vec![s]),
        StringOrVec::Vec(v) => Ok(v),
    }
}

fn deserialize_optional_string_or_vec<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_string_or_vec(deserializer).map(Some)
}

fn apply_raw_all_cops(config: &mut AllCopsConfig, raw: RawAllCops) {
    if raw.inherit_mode.is_some() {
        config.inherit_mode = raw.inherit_mode;
    }
    if let Some(include) = raw.include {
        config.include = include;
        config.include_present = true;
    }
    if let Some(exclude) = raw.exclude {
        config.exclude = exclude;
        config.exclude_present = true;
    }
    if let Some(ruby_interpreters) = raw.ruby_interpreters {
        config.ruby_interpreters = ruby_interpreters;
        config.ruby_interpreters_present = true;
    }
    if raw.target_ruby_version.is_some() {
        config.target_ruby_version = raw.target_ruby_version;
    }
    if raw.use_cache.is_some() {
        config.use_cache = raw.use_cache;
    }
    if raw.cache_root_directory.is_some() {
        config.cache_root_directory = raw.cache_root_directory;
    }
    if raw.new_cops.is_some() {
        config.new_cops = raw.new_cops;
    }
    if raw.disabled_by_default.is_some() {
        config.disabled_by_default = raw.disabled_by_default;
    }
    if raw.enabled_by_default.is_some() {
        config.enabled_by_default = raw.enabled_by_default;
    }
    if raw.active_support_extensions_enabled.is_some() {
        config.active_support_extensions_enabled = raw.active_support_extensions_enabled;
    }
}

fn ruby_shebang_file(
    file_path: &Path,
    mut interpreters: impl Iterator<Item = impl AsRef<str>>,
) -> bool {
    if file_path.extension().is_some() {
        return false;
    }
    let Ok(file) = std::fs::File::open(file_path) else {
        return false;
    };
    let mut first_line = Vec::new();
    if std::io::BufReader::new(file)
        .read_until(b'\n', &mut first_line)
        .is_err()
    {
        return false;
    }
    first_line.starts_with(b"#!")
        && interpreters.any(|interpreter| {
            let interpreter = interpreter.as_ref().as_bytes();
            if interpreter.is_empty() {
                return true;
            }
            first_line
                .windows(interpreter.len())
                .any(|part| part == interpreter)
        })
}

fn deserialize_optional_f64<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum F64Scalar {
        Float(f64),
        Int(i64),
        String(String),
    }

    let Some(value) = Option::<F64Scalar>::deserialize(deserializer)? else {
        return Ok(None);
    };

    match value {
        F64Scalar::Float(value) => Ok(Some(value)),
        F64Scalar::Int(value) => Ok(Some(value as f64)),
        F64Scalar::String(value) => value
            .parse::<f64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

fn yaml_string_or_vec(value: &serde_yaml::Value) -> Vec<String> {
    match value {
        serde_yaml::Value::String(s) => vec![s.clone()],
        serde_yaml::Value::Sequence(seq) => seq
            .iter()
            .filter_map(|value| value.as_str().map(ToOwned::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_rubocop_yaml(
    content: &str,
    source_path: Option<&Path>,
) -> Result<serde_yaml::Value, ConfigError> {
    let psych_compatible = quote_psych_string_scalars(content);
    let mut value = match parse_yaml_documents(&psych_compatible) {
        Ok(value) => value,
        Err(error) if error.to_string().contains("duplicate entry") => {
            parse_duplicate_yaml_with_ruby(content, source_path)?
        }
        Err(error) => return Err(ConfigError::ParseError(error.to_string())),
    };
    value
        .apply_merge()
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    normalize_ruby_yaml_value(&mut value)?;
    if value.is_null() {
        value = serde_yaml::Value::Mapping(serde_yaml::Mapping::new());
    } else if !value.is_mapping() {
        let path = source_path
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(configuration)".to_string());
        return Err(ConfigError::ParseError(format!(
            "Malformed configuration in {path}"
        )));
    }
    Ok(value)
}

/// Psych uses YAML 1.2 boolean semantics, while serde_yaml treats YAML 1.1
/// `on`, `off`, `yes`, and `no` as booleans. Quote only standalone plain
/// scalar tokens before serde parsing; quoted/comment/block-scalar text stays
/// byte-for-byte untouched.
fn quote_psych_string_scalars(content: &str) -> Cow<'_, str> {
    let mut output = String::with_capacity(content.len());
    let mut changed = false;
    let mut block_indent = None;

    for line in content.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let indent = body.bytes().take_while(|byte| *byte == b' ').count();
        if let Some(parent_indent) = block_indent {
            if body.trim().is_empty() || indent > parent_indent {
                output.push_str(line);
                continue;
            }
            block_indent = None;
        }

        let (quoted, line_changed) = quote_psych_scalars_on_line(body);
        changed |= line_changed;
        output.push_str(&quoted);
        if line.ends_with('\n') {
            output.push('\n');
        }
        if yaml_block_scalar_header(body) {
            block_indent = Some(indent);
        }
    }

    if changed {
        Cow::Owned(output)
    } else {
        Cow::Borrowed(content)
    }
}

/// Serialize YAML without allowing serde_yaml's YAML 1.1 boolean vocabulary
/// to change strings that Psych preserves.
pub fn to_psych_yaml(value: &serde_yaml::Value) -> Result<String, serde_yaml::Error> {
    serde_yaml::to_string(value).map(|yaml| quote_psych_string_scalars(&yaml).into_owned())
}

fn quote_psych_scalars_on_line(line: &str) -> (Cow<'_, str>, bool) {
    let bytes = line.as_bytes();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut index = 0;
    let mut single_quoted = false;
    let mut double_quoted = false;

    while index < bytes.len() {
        match bytes[index] {
            b'#' if !single_quoted && !double_quoted && is_yaml_comment_start(bytes, index) => {
                break;
            }
            b'\'' if !double_quoted => {
                if single_quoted && bytes.get(index + 1) == Some(&b'\'') {
                    index += 2;
                    continue;
                }
                single_quoted = !single_quoted;
                index += 1;
            }
            b'"' if !single_quoted => {
                let escaped = bytes[..index]
                    .iter()
                    .rev()
                    .take_while(|byte| **byte == b'\\')
                    .count()
                    % 2
                    == 1;
                if !escaped {
                    double_quoted = !double_quoted;
                }
                index += 1;
            }
            byte if !single_quoted && !double_quoted && byte.is_ascii_alphabetic() => {
                let start = index;
                index += 1;
                while bytes.get(index).is_some_and(u8::is_ascii_alphabetic) {
                    index += 1;
                }
                let token = &line[start..index];
                if is_yaml_11_string_token(token)
                    && standalone_plain_yaml_scalar(bytes, start, index)
                {
                    output.push_str(&line[cursor..start]);
                    output.push('\'');
                    output.push_str(token);
                    output.push('\'');
                    cursor = index;
                }
            }
            _ => index += 1,
        }
    }

    if cursor == 0 {
        (Cow::Borrowed(line), false)
    } else {
        output.push_str(&line[cursor..]);
        (Cow::Owned(output), true)
    }
}

fn is_yaml_comment_start(bytes: &[u8], index: usize) -> bool {
    index == 0 || bytes[index - 1].is_ascii_whitespace()
}

fn is_yaml_11_string_token(token: &str) -> bool {
    token.eq_ignore_ascii_case("on")
        || token.eq_ignore_ascii_case("off")
        || token.eq_ignore_ascii_case("yes")
        || token.eq_ignore_ascii_case("no")
}

fn standalone_plain_yaml_scalar(bytes: &[u8], start: usize, end: usize) -> bool {
    let previous = bytes[..start]
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace());
    let starts_scalar = match previous.map(|index| (index, bytes[index])) {
        None => true,
        Some((_, b'[' | b'{' | b',')) => true,
        Some((index, b':' | b'-')) => start > index + 1,
        _ => false,
    };
    if !starts_scalar {
        return false;
    }

    match bytes[end..]
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .map(|offset| bytes[end + offset])
    {
        None | Some(b'#' | b',' | b']' | b'}' | b':') => true,
        _ => false,
    }
}

fn yaml_block_scalar_header(line: &str) -> bool {
    let mut single_quoted = false;
    let mut double_quoted = false;
    let mut comment_start = line.len();
    for (index, byte) in line.bytes().enumerate() {
        match byte {
            b'#' if !single_quoted
                && !double_quoted
                && is_yaml_comment_start(line.as_bytes(), index) =>
            {
                comment_start = index;
                break;
            }
            b'\'' if !double_quoted => single_quoted = !single_quoted,
            b'"' if !single_quoted => double_quoted = !double_quoted,
            _ => {}
        }
    }
    let scalar = line[..comment_start].trim_end();
    let Some(token) = scalar.split_ascii_whitespace().next_back() else {
        return false;
    };
    token.starts_with('|') || token.starts_with('>')
}

fn parse_rubocop_raw_config(
    content: &str,
    source_path: Option<&Path>,
) -> Result<RawConfig, ConfigError> {
    let yaml = parse_rubocop_yaml(content, source_path)?;
    let top_level_order = yaml
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(key, _)| key.as_str())
        .map(|key| canonical_cop_name(key).to_string())
        .collect();
    let mut raw: RawConfig =
        serde_yaml::from_value(yaml).map_err(|error| ConfigError::ParseError(error.to_string()))?;
    raw.top_level_order = top_level_order;
    Ok(raw)
}

fn parse_yaml_documents(content: &str) -> Result<serde_yaml::Value, serde_yaml::Error> {
    let mut first = None;
    for document in serde_yaml::Deserializer::from_str(content) {
        let value = serde_yaml::Value::deserialize(document)?;
        if first.is_none() {
            first = Some(value);
        }
    }
    Ok(first.unwrap_or_else(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new())))
}

fn normalize_ruby_yaml_value(value: &mut serde_yaml::Value) -> Result<(), ConfigError> {
    match value {
        serde_yaml::Value::Sequence(sequence) => {
            for value in sequence {
                normalize_ruby_yaml_value(value)?;
            }
        }
        serde_yaml::Value::Mapping(mapping) => {
            if mapping
                .get("__ruby_fast_cop_type__")
                .and_then(serde_yaml::Value::as_str)
                == Some("regexp")
            {
                let source = mapping
                    .get("source")
                    .and_then(serde_yaml::Value::as_str)
                    .ok_or_else(|| {
                        ConfigError::ParseError("invalid Ruby regexp YAML value".to_string())
                    })?;
                let options = mapping
                    .get("options")
                    .and_then(serde_yaml::Value::as_u64)
                    .unwrap_or(0);
                *value = serde_yaml::Value::String(normalize_ruby_regexp(source, options as u32));
                return Ok(());
            }

            let old = std::mem::take(mapping);
            for (mut key, mut value) in old {
                normalize_ruby_yaml_value(&mut key)?;
                normalize_ruby_yaml_value(&mut value)?;
                mapping.insert(key, value);
            }
        }
        serde_yaml::Value::Tagged(tagged) => {
            let tag = tagged.tag.to_string();
            let mut inner = std::mem::take(&mut tagged.value);
            normalize_ruby_yaml_value(&mut inner)?;
            if tag == "!ruby/regexp" {
                let scalar = inner.as_str().ok_or_else(|| {
                    ConfigError::ParseError("Ruby regexp YAML tag requires a scalar".to_string())
                })?;
                *value = serde_yaml::Value::String(parse_tagged_ruby_regexp(scalar));
            } else if tag == "!ruby/symbol" {
                let scalar = inner.as_str().ok_or_else(|| {
                    ConfigError::ParseError("Ruby symbol YAML tag requires a scalar".to_string())
                })?;
                *value = serde_yaml::Value::String(scalar.to_string());
            } else {
                let class = tag
                    .rsplit_once(':')
                    .map(|(_, class)| class)
                    .unwrap_or_else(|| tag.trim_start_matches('!'));
                return Err(ConfigError::ParseError(format!(
                    "Tried to load unspecified class: {class}"
                )));
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_tagged_ruby_regexp(value: &str) -> String {
    let Some(rest) = value.strip_prefix('/') else {
        return value.to_string();
    };
    let Some(delimiter) = rest.rfind('/') else {
        return value.to_string();
    };
    let source = &rest[..delimiter];
    let options = &rest[delimiter + 1..];
    let mut flags = String::new();
    if options.contains('i') {
        flags.push('i');
    }
    if options.contains('m') {
        flags.push('s');
    }
    if options.contains('x') {
        flags.push('x');
    }
    if flags.is_empty() {
        source.to_string()
    } else {
        format!("(?{flags}:{source})")
    }
}

fn normalize_ruby_regexp(source: &str, options: u32) -> String {
    let mut flags = String::new();
    if options & 1 != 0 {
        flags.push('i');
    }
    if options & 4 != 0 {
        flags.push('s');
    }
    if options & 2 != 0 {
        flags.push('x');
    }
    if flags.is_empty() {
        source.to_string()
    } else {
        format!("(?{flags}:{source})")
    }
}

fn parse_duplicate_yaml_with_ruby(
    content: &str,
    source_path: Option<&Path>,
) -> Result<serde_yaml::Value, ConfigError> {
    let script = r###"
require 'json'
require 'psych'

yaml = STDIN.read
tree = Psych.parse_stream(yaml, filename: ARGV.fetch(0))
duplicates = []
walk = lambda do |node|
  if node.is_a?(Psych::Nodes::Mapping)
    keys = {}
    node.children.each_slice(2) do |key, child|
      if key.is_a?(Psych::Nodes::Scalar)
        duplicates << [key.value, keys[key.value].start_line + 1, key.start_line + 1] if keys[key.value]
        keys[key.value] = key
      end
      walk.call(child)
    end
  elsif node.respond_to?(:children)
    Array(node.children).each { |child| walk.call(child) }
  end
end
walk.call(tree)

data = Psych.safe_load(yaml, permitted_classes: [Regexp, Symbol], aliases: true)
normalize = lambda do |value|
  case value
  when Regexp
    { '__ruby_fast_cop_type__' => 'regexp', 'source' => value.source, 'options' => value.options }
  when Symbol
    value.to_s
  when Hash
    value.to_h { |key, child| [normalize.call(key).to_s, normalize.call(child)] }
  when Array
    value.map { |child| normalize.call(child) }
  else
    value
  end
end

STDOUT.write(JSON.generate('value' => normalize.call(data), 'duplicates' => duplicates))
"###;
    let display_path = source_path
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(configuration)".to_string());
    let mut child = std::process::Command::new("ruby")
        .arg("-e")
        .arg(script)
        .arg(&display_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    child
        .stdin
        .take()
        .ok_or_else(|| ConfigError::ParseError("Ruby YAML stdin unavailable".to_string()))?
        .write_all(content.as_bytes())
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    let output = child
        .wait_with_output()
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    if !output.status.success() {
        return Err(ConfigError::ParseError(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    let mut wrapper: serde_yaml::Value = serde_yaml::from_slice(&output.stdout)
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    if let Some(duplicates) = wrapper
        .get("duplicates")
        .and_then(serde_yaml::Value::as_sequence)
    {
        for duplicate in duplicates {
            let Some(fields) = duplicate.as_sequence() else {
                continue;
            };
            let key = fields.first().and_then(serde_yaml::Value::as_str);
            let previous = fields.get(1).and_then(serde_yaml::Value::as_u64);
            let current = fields.get(2).and_then(serde_yaml::Value::as_u64);
            if let (Some(key), Some(previous), Some(current)) = (key, previous, current) {
                eprintln!(
                    "{}:{}: `{}` is concealed by line {}",
                    display_path, previous, key, current
                );
            }
        }
    }
    wrapper
        .as_mapping_mut()
        .and_then(|mapping| mapping.remove("value"))
        .ok_or_else(|| {
            ConfigError::ParseError("Ruby YAML conversion returned no value".to_string())
        })
}

fn bundle_show(gem_name: &str, current_dir: &Path) -> Option<PathBuf> {
    let output = std::process::Command::new("bundle")
        .arg("show")
        .arg(gem_name)
        .current_dir(current_dir)
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let path_str = String::from_utf8_lossy(&output.stdout);
    let path = PathBuf::from(path_str.trim());
    path.exists().then_some(path)
}

fn cop_name_from_rubocop_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => value.to_str().map(ToOwned::to_owned),
            _ => None,
        })
        .collect();
    let file = parts.pop()?;
    let stem = file.strip_suffix(".rb")?;
    let class_name = snake_to_pascal(stem);
    let department = if parts.is_empty() {
        "Cop".to_string()
    } else {
        parts
            .iter()
            .map(|part| snake_to_pascal(part))
            .collect::<Vec<_>>()
            .join("/")
    };
    Some(format!("{department}/{class_name}"))
}

fn rubocop_version_from_gem_dir(path: &Path) -> Option<(u32, u32, u32)> {
    let name = path.file_name()?.to_str()?;
    let version = name.strip_prefix("rubocop-")?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn target_ruby_versions_from_gem_dir(path: &Path) -> Option<Vec<f64>> {
    let source = std::fs::read_to_string(path.join("lib/rubocop/target_ruby.rb")).ok()?;
    let start = source.find("KNOWN_RUBIES =")?;
    let list = &source[start..];
    let list = &list[list.find('[')? + 1..];
    let list = &list[..list.find("].freeze")?];
    let versions = list
        .split(',')
        .filter_map(|value| value.trim().parse::<f64>().ok())
        .collect::<Vec<_>>();
    (!versions.is_empty()).then_some(versions)
}

fn snake_to_pascal(value: &str) -> String {
    value
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

enum EitherIter<L, R> {
    Left(L),
    Right(R),
}

impl<T, L, R> Iterator for EitherIter<L, R>
where
    L: Iterator<Item = T>,
    R: Iterator<Item = T>,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Left(iter) => iter.next(),
            Self::Right(iter) => iter.next(),
        }
    }
}

impl Config {
    pub fn set_runtime_ignore_disable_comments(&mut self, ignore: bool) {
        self.runtime_ignore_disable_comments = ignore;
    }

    pub fn runtime_ignores_disable_comments(&self) -> bool {
        self.runtime_ignore_disable_comments
    }

    pub fn set_runtime_except(&mut self, selectors: &[String]) {
        self.runtime_except = selectors.iter().cloned().collect();
    }

    pub fn add_excludes_from_higher_level_file(&mut self, path: &Path) -> Result<(), ConfigError> {
        let highest = Self::load_from_file_without_bundled_default(path)?;
        for exclude in &highest.all_cops.exclude {
            let exclude = if Path::new(exclude).is_absolute() {
                exclude.clone()
            } else {
                highest
                    .base_dir
                    .join(exclude)
                    .to_string_lossy()
                    .into_owned()
            };
            if !self.all_cops.exclude.contains(&exclude) {
                self.all_cops.exclude.push(exclude);
            }
        }
        if highest.all_cops.exclude_present {
            self.all_cops.exclude_present = true;
        }
        Ok(())
    }

    pub fn runtime_except_selectors(&self) -> &HashSet<String> {
        &self.runtime_except
    }

    /// Load configuration from .rubocop.yml in the given directory
    pub fn load(dir: &Path) -> Result<Self, ConfigError> {
        let config_path = dir.join(".rubocop.yml");
        if config_path.exists() {
            Self::load_from_file(&config_path)
        } else {
            let mut config = Self::load_bundled_default_config(dir).unwrap_or_default();
            config.base_dir = dir.to_path_buf();
            let supported = config.supported_target_ruby_versions().to_vec();
            config.all_cops.target_ruby_version = Some(resolve_target_ruby_version(
                dir,
                config.all_cops.target_ruby_version,
                &supported,
            ));
            validate_target_ruby_version(config.all_cops.target_ruby_version.unwrap(), &supported)?;
            Ok(config)
        }
    }

    pub fn load_default(dir: &Path) -> Result<Self, ConfigError> {
        let mut config = Self::load_bundled_default_config(dir).unwrap_or_else(|| {
            let mut config = Self::default();
            config.base_dir = dir.to_path_buf();
            config
        });
        config.base_dir = dir.to_path_buf();
        let supported = config.supported_target_ruby_versions().to_vec();
        config.all_cops.target_ruby_version = Some(resolve_target_ruby_version(
            dir,
            config.all_cops.target_ruby_version,
            &supported,
        ));
        validate_target_ruby_version(config.all_cops.target_ruby_version.unwrap(), &supported)?;
        Ok(config)
    }

    /// Load configuration from a specific file
    pub fn load_from_file(path: &Path) -> Result<Self, ConfigError> {
        let mut config = Self::load_from_file_without_bundled_default(path)?;
        if let Some(defaults) = Self::load_bundled_default_config(&config.base_dir) {
            config.merge_base(&defaults);
        }
        let supported = config.supported_target_ruby_versions().to_vec();
        config.all_cops.target_ruby_version = Some(resolve_target_ruby_version(
            &config.base_dir,
            config.all_cops.target_ruby_version,
            &supported,
        ));
        validate_target_ruby_version(config.all_cops.target_ruby_version.unwrap(), &supported)?;
        Ok(config)
    }

    fn load_from_file_without_bundled_default(path: &Path) -> Result<Self, ConfigError> {
        Self::load_from_file_without_bundled_default_with_cache_root(path, None)
    }

    fn load_from_file_without_bundled_default_with_cache_root(
        path: &Path,
        remote_cache_root: Option<&Path>,
    ) -> Result<Self, ConfigError> {
        let base_dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        let content = std::fs::read_to_string(path)
            .map_err(|e| ConfigError::IoError(path.to_path_buf(), e.to_string()))?;
        let content = Self::preprocess_erb_if_needed(path, &content)?;

        let mut config = Self::parse_with_inheritance_from(
            &content,
            &base_dir,
            None,
            remote_cache_root,
            Some(path),
        )?;
        Ok(config)
    }

    fn load_bundled_default_config(base_dir: &Path) -> Option<Self> {
        let lookup = Config {
            base_dir: base_dir.to_path_buf(),
            ..Default::default()
        };
        let rubocop_dir = lookup.resolve_gem_path("rubocop")?;
        let default_config = rubocop_dir.join("config/default.yml");
        if !default_config.exists() {
            return None;
        }
        let mut config = Self::load_from_file_without_bundled_default(&default_config).ok()?;
        for cop_config in config.cops.values_mut() {
            cop_config.enabled_configured = false;
            cop_config.configured_keys.clear();
        }
        // Bundled defaults are options, not a project target source.
        config.all_cops.target_ruby_version = None;
        config.rubocop_version = rubocop_version_from_gem_dir(&rubocop_dir);
        config.supported_target_ruby_versions = target_ruby_versions_from_gem_dir(&rubocop_dir);
        Some(config)
    }

    fn merge_extension_defaults(
        &mut self,
        require: &[String],
        plugins: &[String],
        remote_cache_root: &Path,
    ) {
        let mut loaded = HashSet::new();
        for extension in require.iter().chain(plugins) {
            let Some(gem_name) = extension_gem_name(extension) else {
                continue;
            };
            if !loaded.insert(gem_name.clone()) {
                continue;
            }
            let Some(gem_dir) = self.resolve_gem_path(&gem_name) else {
                continue;
            };
            self.collect_external_cops_from_gem_dir(&gem_dir);
            let default_config = gem_dir.join("config/default.yml");
            if !default_config.exists() {
                continue;
            }
            let Ok(mut extension_config) =
                Self::load_from_file_without_bundled_default_with_cache_root(
                    &default_config,
                    Some(remote_cache_root),
                )
            else {
                continue;
            };
            // Loading a standalone config normally fills a missing target from
            // its own directory. For plugin defaults that directory is the gem,
            // not the inspected project, so never let that inferred value leak.
            extension_config.all_cops.target_ruby_version = None;
            // Extension defaults have bundled-default provenance: a project
            // setting such as DisabledByDefault must still override their
            // Enabled values, while raw option values remain available.
            for cop_config in extension_config.cops.values_mut() {
                cop_config.enabled_configured = false;
                cop_config.configured_keys.clear();
            }
            self.merge_child(&extension_config);
        }
    }

    fn load_remote(url: &str, remote_cache_root: &Path) -> Result<Self, ConfigError> {
        let path = download_remote_config(url, remote_cache_root)?;
        let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let content = std::fs::read_to_string(&path)
            .map_err(|e| ConfigError::IoError(path.to_path_buf(), e.to_string()))?;
        let content = Self::preprocess_erb_if_needed(&path, &content)?;

        Self::parse_with_inheritance_from(
            &content,
            &base_dir,
            Some(url),
            Some(remote_cache_root),
            Some(&path),
        )
    }

    fn preprocess_erb_if_needed(path: &Path, content: &str) -> Result<String, ConfigError> {
        if !content.contains("<%") {
            return Ok(content.to_string());
        }

        let base_dir = path.parent().unwrap_or(Path::new("."));
        let mut command = std::process::Command::new("ruby");
        if std::env::var_os("BUNDLE_GEMFILE").is_some() {
            command.arg("-rbundler/setup");
        }
        let mut child = command
            .arg("-rerb")
            .arg("-e")
            .arg(
                "begin; require 'rubocop'; rescue LoadError; end; \
                 Dir.chdir(ARGV.fetch(0)) { print ERB.new(STDIN.read).result }",
            )
            .arg(base_dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| ConfigError::ErbError(path.to_path_buf(), e.to_string()))?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| ConfigError::ErbError(path.to_path_buf(), "stdin unavailable".into()))?;
        stdin
            .write_all(content.as_bytes())
            .map_err(|e| ConfigError::ErbError(path.to_path_buf(), e.to_string()))?;
        drop(stdin);

        let output = child
            .wait_with_output()
            .map_err(|e| ConfigError::ErbError(path.to_path_buf(), e.to_string()))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ConfigError::ErbError(path.to_path_buf(), stderr));
        }

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn parse_with_inheritance(content: &str, base_dir: &Path) -> Result<Self, ConfigError> {
        Self::parse_with_inheritance_from(content, base_dir, None, None, None)
    }

    fn parse_with_inheritance_from(
        content: &str,
        base_dir: &Path,
        remote_url: Option<&str>,
        inherited_remote_cache_root: Option<&Path>,
        source_path: Option<&Path>,
    ) -> Result<Self, ConfigError> {
        let raw = parse_rubocop_raw_config(content, source_path)?;
        validate_obsolete_cop_names(&raw, base_dir, source_path)?;
        let remote_cache_root = inherited_remote_cache_root
            .map(Path::to_path_buf)
            .unwrap_or_else(|| remote_cache_root_for(&raw));

        let mut config = Config {
            base_dir: base_dir.to_path_buf(),
            ..Default::default()
        };
        config.top_level_order = raw.top_level_order.clone();

        if loader_extensions_enable_active_support(&raw.require, &raw.plugins) {
            config.all_cops.active_support_extensions_enabled = Some(true);
        }
        config.collect_external_cops_from_local_requires(&raw.require);
        let mut extension_defaults = Config {
            base_dir: base_dir.to_path_buf(),
            ..Default::default()
        };
        extension_defaults.merge_extension_defaults(&raw.require, &raw.plugins, &remote_cache_root);

        let local_inherit_mode = raw.inherit_mode.clone();
        config.inherit_mode = local_inherit_mode.clone();
        let mut base_configs = Vec::new();

        // Process inherit_gem first (gems are loaded before files, per RuboCop behavior)
        if let Some(inherit_gems) = raw.inherit_gem {
            for (gem_name, config_paths) in inherit_gems {
                let Some(gem_name) = gem_name.as_str() else {
                    return Err(ConfigError::ParseError(
                        "inherit_gem keys must be gem names".to_string(),
                    ));
                };
                if gem_name == "rubocop" {
                    return Err(ConfigError::GemError(
                        "can't inherit configuration from the rubocop gem".to_string(),
                    ));
                }
                let config_paths: GemConfigPaths = serde_yaml::from_value(config_paths)
                    .map_err(|error| ConfigError::ParseError(error.to_string()))?;
                let paths = match config_paths {
                    GemConfigPaths::Single(s) => vec![s],
                    GemConfigPaths::Multiple(v) => v,
                };

                let Some(gem_dir) = config.resolve_gem_path(gem_name) else {
                    return Err(ConfigError::GemError(format!(
                        "Unable to find gem {gem_name}; is the gem installed?"
                    )));
                };
                config.collect_external_cops_from_gem_dir(&gem_dir);
                for config_path in paths {
                    let full_path = gem_dir.join(&config_path);
                    let inherited = Self::load_from_file_without_bundled_default_with_cache_root(
                        &full_path,
                        Some(&remote_cache_root),
                    )?;
                    base_configs.push(inherited);
                }
            }
        }

        // Process inherit_from (files only - this is how RuboCop works)
        if let Some(inherit) = raw.inherit_from {
            let paths = match inherit {
                InheritFrom::Single(s) => vec![s],
                InheritFrom::Multiple(v) => v,
            };

            for inherit_path in paths {
                base_configs.extend(config.load_inherited_files(
                    &inherit_path,
                    remote_url,
                    &remote_cache_root,
                )?);
            }
        }

        // Process AllCops
        if let Some(all_cops) = raw.all_cops {
            apply_raw_all_cops(&mut config.all_cops, all_cops);
        }

        // Process individual cops
        for (name, value) in raw.cops {
            // Skip non-cop entries
            if is_loader_config_key(&name) {
                continue;
            }

            let cop_config = Self::parse_cop_config(&value)?;
            let name = qualify_config_cop_name(
                canonical_cop_name(&name),
                &config,
                &extension_defaults,
                source_path,
            )?;
            config.cops.insert(name, cop_config);
        }

        for base in base_configs.into_iter().rev() {
            config.merge_base(&base);
        }
        config.merge_base(&extension_defaults);
        validate_all_cops_enablement(&config.all_cops, source_path)?;

        Ok(config)
    }

    /// Load inherited files; the caller folds them in reverse like RuboCop.
    fn load_inherited_files(
        &self,
        inherit_path: &str,
        remote_url: Option<&str>,
        remote_cache_root: &Path,
    ) -> Result<Vec<Config>, ConfigError> {
        if is_remote_path(inherit_path) {
            let inherited = Self::load_remote(inherit_path, remote_cache_root)?;
            return Ok(vec![inherited]);
        }

        if let Some(remote_url) = remote_url {
            let url = resolve_remote_inherit_from(remote_url, inherit_path);
            let inherited = Self::load_remote(&url, remote_cache_root)?;
            return Ok(vec![inherited]);
        }

        let mut inherited_configs = Vec::new();
        for full_path in self.expand_inherit_from(inherit_path) {
            let mut inherited = Self::load_from_file_without_bundled_default_with_cache_root(
                &full_path,
                Some(remote_cache_root),
            )?;
            inherited.rewrite_includes_for_inherited_file(&full_path, &self.base_dir);
            inherited_configs.push(inherited);
        }

        Ok(inherited_configs)
    }

    fn expand_inherit_from(&self, inherit_path: &str) -> Vec<PathBuf> {
        let full_path = if Path::new(inherit_path).is_absolute() {
            PathBuf::from(inherit_path)
        } else {
            self.base_dir.join(inherit_path)
        };

        if !has_glob_metachar(inherit_path) {
            return vec![full_path];
        }

        let Some(pattern) = full_path.to_str() else {
            return vec![full_path];
        };

        let mut paths: Vec<PathBuf> = glob::glob(pattern)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect();
        paths.sort();
        paths
    }

    fn rewrite_includes_for_inherited_file(
        &mut self,
        inherited_config_path: &Path,
        derived_dir: &Path,
    ) {
        let Some(file_name) = inherited_config_path
            .file_name()
            .and_then(|name| name.to_str())
        else {
            return;
        };

        if !file_name.starts_with(".rubocop") {
            return;
        }

        let inherited_dir = inherited_config_path.parent().unwrap_or(Path::new("."));
        rewrite_include_list(&mut self.all_cops.include, inherited_dir, derived_dir);

        for cop_config in self.cops.values_mut() {
            rewrite_include_list(&mut cop_config.include, inherited_dir, derived_dir);
            set_raw_vec(
                &mut cop_config.raw,
                "Include",
                &cop_config.include,
                cop_config.include_present,
            );
        }
    }

    /// Resolve a gem's installation path using Ruby's gem system
    /// This matches RuboCop's behavior: Gem::Specification.find_by_name(gem_name).gem_dir
    fn resolve_gem_path(&self, gem_name: &str) -> Option<PathBuf> {
        // Prefer Bundler when available so inherited config comes from the
        // same bundle RuboCop sees under `bundle exec`.
        if let Some(path) = self.resolve_gem_via_bundler(gem_name) {
            return Some(path);
        }

        if let Some(path) = self.resolve_gem_via_ruby(gem_name) {
            return Some(path);
        }

        None
    }

    /// Use Ruby to find gem path (matches RuboCop's exact behavior)
    fn resolve_gem_via_ruby(&self, gem_name: &str) -> Option<PathBuf> {
        // Run: ruby -e "puts Gem::Specification.find_by_name('gem_name').gem_dir"
        let output = std::process::Command::new("ruby")
            .arg("-e")
            .arg(format!(
                "puts Gem::Specification.find_by_name('{}').gem_dir",
                gem_name
            ))
            .output()
            .ok()?;

        if output.status.success() {
            let path_str = String::from_utf8_lossy(&output.stdout);
            let path = PathBuf::from(path_str.trim());
            if path.exists() {
                return Some(path);
            }
        }

        None
    }

    /// Try to find gem using bundler
    fn resolve_gem_via_bundler(&self, gem_name: &str) -> Option<PathBuf> {
        if let Ok(bundle_gemfile) = std::env::var("BUNDLE_GEMFILE") {
            let bundle_path = PathBuf::from(bundle_gemfile);
            let bundle_dir = if bundle_path.is_dir() {
                bundle_path
            } else {
                bundle_path.parent()?.to_path_buf()
            };
            if let Some(path) = bundle_show(gem_name, &bundle_dir) {
                return Some(path);
            }
        }

        // Find Gemfile.lock in base_dir or parents
        let mut search_dir = self.base_dir.clone();
        loop {
            if search_dir.join("Gemfile.lock").exists() {
                if let Some(path) = bundle_show(gem_name, &search_dir) {
                    return Some(path);
                }
                break;
            }
            if !search_dir.pop() {
                break;
            }
        }
        None
    }

    fn collect_external_cops_from_gem_dir(&mut self, gem_dir: &Path) {
        self.collect_external_cops_from_dir(&gem_dir.join("lib/rubocop/cop"));
    }

    fn collect_external_cops_from_local_requires(&mut self, require: &[String]) {
        if require
            .iter()
            .any(|path| path.starts_with("./") || path.starts_with("../") || path.starts_with('/'))
        {
            self.collect_external_cops_from_dir(&self.base_dir.join("rubocop/cop"));
        }
    }

    fn collect_external_cops_from_dir(&mut self, cop_dir: &Path) {
        self.collect_external_cops_from_dir_with_root(cop_dir, cop_dir);
    }

    fn collect_external_cops_from_dir_with_root(&mut self, root: &Path, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                self.collect_external_cops_from_dir_with_root(root, &path);
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) != Some("rb") {
                continue;
            }
            if let Some(cop_name) = cop_name_from_rubocop_path(root, &path) {
                if !crate::cops::registry::is_registered(&cop_name) {
                    self.unsupported_cops.insert(cop_name);
                }
            }
        }
    }

    fn effective_inherit_mode(&self) -> InheritMode {
        self.inherit_mode.clone().unwrap_or_default()
    }

    /// Merge a lower-priority inherited/default config into this derived config.
    /// RuboCop starts with the local hash, folds base configs in reverse order,
    /// and visits each base's mappings in insertion order. A base `inherit_mode`
    /// therefore affects only mappings that follow it.
    fn merge_base(&mut self, base: &Config) {
        for key in &base.top_level_order {
            let key_already_present = match key.as_str() {
                "inherit_mode" => self.inherit_mode.is_some(),
                "AllCops" => self.top_level_order.iter().any(|item| item == "AllCops"),
                key if is_loader_config_key(key) => true,
                name => self.cops.contains_key(name),
            };
            match key.as_str() {
                "inherit_mode" => {
                    let mut merged_root_mode = base.inherit_mode.clone();
                    merge_inherit_mode(&mut merged_root_mode, &self.inherit_mode);
                    self.inherit_mode = merged_root_mode;
                }
                "AllCops" => self.merge_base_all_cops(base),
                key if is_loader_config_key(key) => continue,
                name => {
                    let Some(base_cop) = base.cops.get(name) else {
                        continue;
                    };
                    self.merge_base_cop(name, base_cop);
                }
            }
            if !key_already_present {
                self.top_level_order.push(key.clone());
            }
        }

        if self.rubocop_version.is_none() {
            self.rubocop_version = base.rubocop_version;
        }
        if self.supported_target_ruby_versions.is_none() {
            self.supported_target_ruby_versions = base.supported_target_ruby_versions.clone();
        }
        if self.all_cops.active_support_extensions_enabled.is_none() {
            self.all_cops.active_support_extensions_enabled =
                base.all_cops.active_support_extensions_enabled;
        }
        self.unsupported_cops
            .extend(base.unsupported_cops.iter().cloned());
    }

    fn merge_base_all_cops(&mut self, base: &Config) {
        let root_mode = self.effective_inherit_mode();
        let derived_all_cops_mode = self.all_cops.inherit_mode.clone();
        let base_all_cops_mode = base.all_cops.inherit_mode.clone();
        let section_root_mode = derived_all_cops_mode.as_ref().unwrap_or(&root_mode);
        let all_cops_union = |key: &str| {
            should_union_setting(
                key,
                [
                    derived_all_cops_mode.as_ref(),
                    base_all_cops_mode.as_ref(),
                    Some(section_root_mode),
                ],
            )
        };

        merge_base_vec_setting(
            &mut self.all_cops.include,
            &mut self.all_cops.include_present,
            &base.all_cops.include,
            base.all_cops.include_present,
            all_cops_union("Include"),
        );
        merge_base_vec_setting(
            &mut self.all_cops.exclude,
            &mut self.all_cops.exclude_present,
            &base.all_cops.exclude,
            base.all_cops.exclude_present,
            all_cops_union("Exclude"),
        );
        merge_base_vec_setting(
            &mut self.all_cops.ruby_interpreters,
            &mut self.all_cops.ruby_interpreters_present,
            &base.all_cops.ruby_interpreters,
            base.all_cops.ruby_interpreters_present,
            all_cops_union("RubyInterpreters"),
        );
        let mut merged_all_cops_mode = base_all_cops_mode;
        merge_inherit_mode(&mut merged_all_cops_mode, &derived_all_cops_mode);
        self.all_cops.inherit_mode = merged_all_cops_mode;

        if self.all_cops.target_ruby_version.is_none() {
            self.all_cops.target_ruby_version = base.all_cops.target_ruby_version;
        }
        if self.all_cops.use_cache.is_none() {
            self.all_cops.use_cache = base.all_cops.use_cache;
        }
        if self.all_cops.cache_root_directory.is_none() {
            self.all_cops.cache_root_directory = base.all_cops.cache_root_directory.clone();
        }
        if self.all_cops.new_cops.is_none() {
            self.all_cops.new_cops = base.all_cops.new_cops.clone();
        }
        if self.all_cops.disabled_by_default.is_none() {
            self.all_cops.disabled_by_default = base.all_cops.disabled_by_default;
        }
        if self.all_cops.enabled_by_default.is_none() {
            self.all_cops.enabled_by_default = base.all_cops.enabled_by_default;
        }
        if self.all_cops.active_support_extensions_enabled.is_none() {
            self.all_cops.active_support_extensions_enabled =
                base.all_cops.active_support_extensions_enabled;
        }
    }

    fn merge_base_cop(&mut self, name: &str, base_cop: &CopConfig) {
        let root_mode = self.effective_inherit_mode();
        self.cops
            .entry(name.to_string())
            .and_modify(|derived_cop| {
                let mut merged = base_cop.clone();
                merged.merge(derived_cop, &root_mode);
                *derived_cop = merged;
            })
            .or_insert_with(|| base_cop.clone());
    }

    fn merge_child(&mut self, other: &Config) {
        let mut inherited_mode = self.inherit_mode.clone();
        merge_inherit_mode(&mut inherited_mode, &other.inherit_mode);
        let inherit_mode = inherited_mode.unwrap_or_default();
        let base_all_cops_mode = self.all_cops.inherit_mode.clone();
        let derived_all_cops_mode = other.all_cops.inherit_mode.clone();
        let section_root_mode = derived_all_cops_mode.as_ref().unwrap_or(&inherit_mode);
        let all_cops_union = |key: &str| {
            should_union_setting(
                key,
                [
                    derived_all_cops_mode.as_ref(),
                    base_all_cops_mode.as_ref(),
                    Some(section_root_mode),
                ],
            )
        };
        // Merge AllCops includes and excludes
        if other.all_cops.include_present {
            merge_present_vec_setting(
                &mut self.all_cops.include,
                &other.all_cops.include,
                all_cops_union("Include"),
            );
            self.all_cops.include_present = true;
        }
        if other.all_cops.exclude_present {
            merge_present_vec_setting(
                &mut self.all_cops.exclude,
                &other.all_cops.exclude,
                all_cops_union("Exclude"),
            );
            self.all_cops.exclude_present = true;
        }
        if other.all_cops.ruby_interpreters_present {
            merge_present_vec_setting(
                &mut self.all_cops.ruby_interpreters,
                &other.all_cops.ruby_interpreters,
                all_cops_union("RubyInterpreters"),
            );
            self.all_cops.ruby_interpreters_present = true;
        }

        if other.all_cops.target_ruby_version.is_some() {
            self.all_cops.target_ruby_version = other.all_cops.target_ruby_version;
        }
        if other.all_cops.use_cache.is_some() {
            self.all_cops.use_cache = other.all_cops.use_cache;
        }
        if other.all_cops.cache_root_directory.is_some() {
            self.all_cops.cache_root_directory = other.all_cops.cache_root_directory.clone();
        }
        if other.all_cops.new_cops.is_some() {
            self.all_cops.new_cops = other.all_cops.new_cops.clone();
        }
        if other.all_cops.disabled_by_default.is_some() {
            self.all_cops.disabled_by_default = other.all_cops.disabled_by_default;
        }
        if other.all_cops.enabled_by_default.is_some() {
            self.all_cops.enabled_by_default = other.all_cops.enabled_by_default;
        }
        if other.all_cops.active_support_extensions_enabled.is_some() {
            self.all_cops.active_support_extensions_enabled =
                other.all_cops.active_support_extensions_enabled;
        }
        if other.rubocop_version.is_some() {
            self.rubocop_version = other.rubocop_version;
        }
        if other.supported_target_ruby_versions.is_some() {
            self.supported_target_ruby_versions = other.supported_target_ruby_versions.clone();
        }
        self.unsupported_cops
            .extend(other.unsupported_cops.iter().cloned());
        merge_inherit_mode(&mut self.inherit_mode, &other.inherit_mode);
        merge_inherit_mode(
            &mut self.all_cops.inherit_mode,
            &other.all_cops.inherit_mode,
        );

        // Merge cops (other takes precedence)
        for (name, cop_config) in &other.cops {
            self.cops
                .entry(name.clone())
                .and_modify(|existing| {
                    existing.merge(cop_config, &inherit_mode);
                })
                .or_insert_with(|| cop_config.clone());
        }
        let mut known_keys: HashSet<String> = self.top_level_order.iter().cloned().collect();
        for key in &other.top_level_order {
            if known_keys.insert(key.clone()) {
                self.top_level_order.push(key.clone());
            }
        }
    }

    fn parse_cop_config(value: &serde_yaml::Value) -> Result<CopConfig, ConfigError> {
        let mut config = CopConfig::default();

        if let serde_yaml::Value::Mapping(map) = value {
            for (key, val) in map {
                if let serde_yaml::Value::String(key_str) = key {
                    match key_str.as_str() {
                        "Enabled" => {
                            config.enabled_configured = true;
                            if val.as_str() == Some("pending") {
                                config.enabled_pending = true;
                            } else {
                                config.enabled = val.as_bool();
                            }
                        }
                        "Exclude" => {
                            config.exclude = yaml_string_or_vec(val);
                            config.exclude_present = true;
                        }
                        "Include" => {
                            config.include = yaml_string_or_vec(val);
                            config.include_present = true;
                        }
                        "Severity" => {
                            config.severity = val.as_str().map(String::from);
                        }
                        "EnforcedStyle" => {
                            config.enforced_style = val.as_str().map(String::from);
                        }
                        "Max" => {
                            config.max = val.as_u64().map(|v| v as usize);
                        }
                        "AllowSafeAssignment" => {
                            config.allow_safe_assignment = val.as_bool();
                        }
                        "CountComments" => {
                            config.count_comments = val.as_bool();
                        }
                        "inherit_mode" => {
                            config.inherit_mode = parse_inherit_mode_value(val);
                        }
                        _ => {}
                    }
                    // Store all raw values for custom processing
                    config.raw.insert(key_str.clone(), val.clone());
                    config.configured_keys.insert(key_str.clone());
                }
            }
        }

        Ok(config)
    }

    /// Check if a file should be excluded globally
    pub fn is_excluded(&self, file_path: &Path) -> bool {
        if self.runtime_ignore_global_exclusions {
            return false;
        }
        for pattern in self.effective_all_cops_exclude() {
            if self.matches_path_pattern(file_path, pattern) {
                return true;
            }
        }
        false
    }

    /// Check if a file should be discovered when a directory is passed.
    pub fn should_inspect_file(&self, file_path: &Path) -> bool {
        if self.is_excluded(file_path) {
            return false;
        }
        if self.is_hidden_path(file_path)
            && !self.all_cops.include.iter().any(|pattern| {
                (pattern.starts_with('.') || pattern.contains("/."))
                    && self.matches_path_pattern(file_path, pattern)
            })
        {
            return false;
        }

        self.is_recognized_file(file_path)
    }

    /// Check whether a path is a Ruby file recognized by AllCops/Include.
    ///
    /// RuboCop also recognizes extensionless executables with a Ruby shebang.
    /// This check intentionally does not apply AllCops/Exclude: explicit target
    /// selection controls recognition and exclusion independently.
    pub fn is_recognized_file(&self, file_path: &Path) -> bool {
        self.matches_all_cops_include(file_path) || self.has_ruby_shebang(file_path)
    }

    /// Match only effective AllCops/Include patterns.
    pub fn matches_all_cops_include(&self, file_path: &Path) -> bool {
        self.effective_all_cops_include()
            .any(|pattern| self.matches_path_pattern(file_path, pattern))
    }

    /// Recognize an extensionless executable using effective RubyInterpreters.
    pub fn has_ruby_shebang(&self, file_path: &Path) -> bool {
        ruby_shebang_file(file_path, self.effective_ruby_interpreters())
    }

    /// Return a runtime copy that retains cop-specific scope but ignores
    /// AllCops/Exclude. RuboCop uses this for explicit file arguments unless
    /// `--force-exclusion` is supplied.
    pub fn without_global_exclusions(&self) -> Self {
        let mut config = self.clone();
        config.runtime_ignore_global_exclusions = true;
        config
    }

    /// Check if a file should be excluded for a specific cop
    pub fn is_excluded_for_cop(&self, file_path: &Path, cop_name: &str) -> bool {
        // Check global excludes first
        if self.is_excluded(file_path) {
            return true;
        }

        self.effective_cop_patterns(cop_name, false)
            .is_some_and(|patterns| {
                patterns
                    .iter()
                    .any(|pattern| self.matches_path_pattern(file_path, pattern))
            })
    }

    pub fn is_included_for_cop(&self, file_path: &Path, cop_name: &str) -> bool {
        if let Some(patterns) = self.effective_cop_patterns(cop_name, true) {
            return patterns
                .iter()
                .any(|pattern| self.matches_path_pattern(file_path, pattern));
        }

        if cop_name == "Gemspec/RubyVersionGlobalsUsage" {
            return file_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".gemspec"));
        }

        true
    }

    fn effective_cop_patterns(&self, cop_name: &str, include: bool) -> Option<&[String]> {
        fn select(config: &CopConfig, include: bool) -> Option<&[String]> {
            if include {
                config.include_present.then_some(config.include.as_slice())
            } else {
                config.exclude_present.then_some(config.exclude.as_slice())
            }
        }
        if let Some(patterns) = self
            .cops
            .get(cop_name)
            .and_then(|config| select(config, include))
        {
            return Some(patterns);
        }
        cop_name
            .split_once('/')
            .and_then(|(department, _)| self.cops.get(department))
            .and_then(|config| select(config, include))
    }

    /// Check if a cop is enabled.
    ///
    /// Resolution order, mirroring RuboCop:
    /// 1. Per-cop `Enabled: <bool>` in user config — wins outright.
    /// 2. Cop in `DISABLED_BY_DEFAULT` (RuboCop ships `Enabled: false`) → off
    ///    unless the user explicitly enabled it (handled by step 1).
    /// 3. Cop in `PENDING_BY_DEFAULT` (RuboCop ships `Enabled: pending`) → off
    ///    unless `AllCops.NewCops: enable` is set.
    /// 4. Otherwise → enabled.
    pub fn is_cop_enabled(&self, cop_name: &str) -> bool {
        if let Some(cop_config) = self.cops.get(cop_name) {
            if cop_config.enabled_configured {
                if let Some(explicit) = cop_config.enabled {
                    return explicit;
                }
                if cop_config.enabled_pending {
                    return matches!(self.all_cops.new_cops.as_deref(), Some("enable"));
                }
            }
        }
        if let Some(department) = cop_name.split('/').next() {
            if let Some(department_config) = self.cops.get(department) {
                if department_config.enabled_configured {
                    if let Some(explicit) = department_config.enabled {
                        return explicit;
                    }
                }
            }
        }
        if self.all_cops.disabled_by_default == Some(true) {
            return false;
        }
        if self.all_cops.enabled_by_default == Some(true) {
            return true;
        }
        if let Some(cop_config) = self.cops.get(cop_name) {
            if !cop_config.enabled_configured {
                if cop_config.enabled_pending {
                    return matches!(self.all_cops.new_cops.as_deref(), Some("enable"));
                }
                if let Some(default) = cop_config.enabled {
                    return default;
                }
            }
        }
        if crate::cop_defaults::DISABLED_BY_DEFAULT.contains(&cop_name) {
            return false;
        }
        if crate::cop_defaults::PENDING_BY_DEFAULT.contains(&cop_name) {
            return matches!(self.all_cops.new_cops.as_deref(), Some("enable"));
        }
        true
    }

    /// Whether RuboCop considers this cop's autocorrection safe for `-a`.
    ///
    /// RuboCop requires both `Safe` and `SafeAutoCorrect`; explicit/effective
    /// cop config wins, with generated v1.85 defaults as the fallback.
    pub fn is_safe_autocorrect(&self, cop_name: &str) -> bool {
        let cop_config = self.cops.get(cop_name);
        let safe = cop_config
            .and_then(|cop| cop.raw.get("Safe"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or_else(|| !crate::cop_defaults::UNSAFE.contains(&cop_name));
        let safe_autocorrect = cop_config
            .and_then(|cop| cop.raw.get("SafeAutoCorrect"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or_else(|| !crate::cop_defaults::UNSAFE_AUTOCORRECT.contains(&cop_name));
        safe && safe_autocorrect
    }

    /// Whether per-cop configuration permits autocorrection.
    ///
    /// RuboCop treats `false` and `disabled` identically. `contextual` remains
    /// enabled for normal CLI runs but is withheld in editor/LSP mode.
    pub fn is_autocorrect_enabled(&self, cop_name: &str, editor_mode: bool) -> bool {
        match self
            .cops
            .get(cop_name)
            .and_then(|cop| cop.raw.get("AutoCorrect"))
        {
            Some(serde_yaml::Value::Bool(false)) => false,
            Some(serde_yaml::Value::String(value)) if value == "disabled" => false,
            Some(serde_yaml::Value::String(value)) if value == "contextual" && editor_mode => false,
            _ => true,
        }
    }

    /// Whether RuboCop considers this cop safe for `--safe` inspection.
    pub fn is_safe(&self, cop_name: &str) -> bool {
        self.cops
            .get(cop_name)
            .and_then(|cop| cop.raw.get("Safe"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or_else(|| !crate::cop_defaults::UNSAFE.contains(&cop_name))
    }

    /// Get cop configuration
    pub fn get_cop_config(&self, cop_name: &str) -> Option<&CopConfig> {
        self.cops.get(canonical_cop_name(cop_name))
    }

    /// Return the effective public configuration RuboCop exposes for a cop.
    ///
    /// `CopConfig::raw` retains every registered option, while `Enabled` is
    /// resolved through per-cop, department, and AllCops defaults.
    pub fn effective_cop_config(&self, cop_name: &str) -> Option<serde_yaml::Mapping> {
        let cop_name = canonical_cop_name(cop_name);
        let cop = self.cops.get(cop_name)?;
        let mut entries: Vec<_> = cop.raw.iter().collect();
        entries.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));

        let mut mapping = serde_yaml::Mapping::new();
        for (key, value) in entries {
            let value = if key == "Enabled" {
                self.displayed_cop_enabled(cop_name, cop)
            } else if key == "Exclude" {
                display_excludes(value, &self.base_dir)
            } else {
                value.clone()
            };
            mapping.insert(serde_yaml::Value::String(key.clone()), value);
        }
        if !mapping.contains_key("Enabled") {
            mapping.insert(
                serde_yaml::Value::String("Enabled".to_string()),
                self.displayed_cop_enabled(cop_name, cop),
            );
        }
        Some(mapping)
    }

    fn displayed_cop_enabled(&self, cop_name: &str, cop: &CopConfig) -> serde_yaml::Value {
        // RuboCop's syntax cop is mandatory and stays enabled even when the
        // project disables every cop by default.
        if cop_name == "Lint/Syntax" {
            return serde_yaml::Value::Bool(true);
        }
        if self.all_cops.disabled_by_default == Some(true)
            || self.all_cops.enabled_by_default == Some(true)
        {
            return serde_yaml::Value::Bool(self.is_cop_enabled(cop_name));
        }
        if cop.raw.get("Enabled").and_then(serde_yaml::Value::as_bool) == Some(true) {
            return serde_yaml::Value::Bool(true);
        }
        if let Some(department) = cop_name.split('/').next()
            && self
                .cops
                .get(department)
                .and_then(|config| config.raw.get("Enabled"))
                .and_then(serde_yaml::Value::as_bool)
                == Some(false)
        {
            return serde_yaml::Value::Bool(false);
        }
        cop.raw
            .get("Enabled")
            .cloned()
            .unwrap_or(serde_yaml::Value::Bool(true))
    }

    /// Deserialize a cop's raw YAML config into a typed struct.
    ///
    /// If the cop has no entry in `.rubocop.yml`, or deserialization fails,
    /// returns `T::default()`. Callers typically define a `#[derive(Deserialize, Default)]`
    /// struct with `#[serde(default, rename_all = "PascalCase")]` so YAML keys like
    /// `AllowedMethods` map to struct fields like `allowed_methods`.
    ///
    /// # Example
    /// ```ignore
    /// #[derive(Default, serde::Deserialize)]
    /// #[serde(default, rename_all = "PascalCase")]
    /// struct Cfg {
    ///     enforced_style: String,
    ///     max: usize,
    /// }
    /// let c: Cfg = config.typed("Style/Foo");
    /// ```
    pub fn typed<T: serde::de::DeserializeOwned + Default>(&self, cop_name: &str) -> T {
        let Some(cc) = self.get_cop_config(cop_name) else {
            return T::default();
        };
        let mapping = cc
            .raw
            .iter()
            .map(|(key, value)| (serde_yaml::Value::String(key.clone()), value.clone()))
            .collect();
        serde_yaml::from_value(serde_yaml::Value::Mapping(mapping)).unwrap_or_default()
    }

    /// Get AllCops/Include patterns
    pub fn all_cops_include(&self) -> Option<Vec<String>> {
        Some(
            self.effective_all_cops_include()
                .map(ToOwned::to_owned)
                .collect(),
        )
    }

    fn effective_all_cops_include(&self) -> impl Iterator<Item = &str> {
        let configured = self.all_cops.include.iter().map(String::as_str);
        let defaults = DEFAULT_ALL_COPS_INCLUDE.iter().copied();
        if self.all_cops.include_present {
            EitherIter::Left(configured)
        } else {
            EitherIter::Right(defaults)
        }
    }

    fn effective_all_cops_exclude(&self) -> impl Iterator<Item = &str> {
        let configured = self.all_cops.exclude.iter().map(String::as_str);
        let defaults = DEFAULT_ALL_COPS_EXCLUDE.iter().copied();
        if self.all_cops.exclude_present {
            EitherIter::Left(configured)
        } else {
            EitherIter::Right(defaults)
        }
    }

    fn effective_ruby_interpreters(&self) -> impl Iterator<Item = &str> {
        let configured = self.all_cops.ruby_interpreters.iter().map(String::as_str);
        let defaults = DEFAULT_RUBY_INTERPRETERS.iter().copied();
        if self.all_cops.ruby_interpreters_present {
            EitherIter::Left(configured)
        } else {
            EitherIter::Right(defaults)
        }
    }

    fn is_hidden_path(&self, file_path: &Path) -> bool {
        let relative = file_path.strip_prefix(&self.base_dir).unwrap_or(file_path);
        relative.components().any(|component| match component {
            Component::Normal(name) => name.to_string_lossy().starts_with('.'),
            _ => false,
        })
    }

    fn matches_pattern(&self, file_path: &str, pattern: &str) -> bool {
        let compiled = {
            let mut cache = self
                .pattern_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(compiled) = cache.get(pattern) {
                compiled.clone()
            } else {
                let compiled = compile_pattern(pattern);
                cache.insert(pattern.to_string(), compiled.clone());
                compiled
            }
        };
        let Some(compiled) = compiled else {
            return false;
        };

        // Try direct match first
        if compiled.matcher.is_match(file_path) {
            return true;
        }
        // globset treats the slash after a leading `**` as mandatory, while
        // Ruby File.fnmatch lets `**/` consume zero directories.
        if compiled
            .root_matcher
            .as_ref()
            .is_some_and(|matcher| matcher.is_match(file_path))
        {
            return true;
        }

        // Strip leading "./" from path
        let normalized_path = file_path.trim_start_matches("./");
        if compiled.matcher.is_match(normalized_path) {
            return true;
        }

        // Try pattern without leading "./" if it has one
        if compiled
            .normalized_matcher
            .as_ref()
            .is_some_and(|matcher| matcher.is_match(file_path) || matcher.is_match(normalized_path))
        {
            return true;
        }

        false
    }

    fn matches_path_pattern(&self, file_path: &Path, pattern: &str) -> bool {
        let pattern_is_absolute = Path::new(pattern).is_absolute();
        let raw = file_path.to_string_lossy();
        if (!file_path.is_absolute() || pattern_is_absolute) && self.matches_pattern(&raw, pattern)
        {
            return true;
        }

        let absolute = std::path::absolute(file_path).unwrap_or_else(|_| file_path.to_path_buf());
        let absolute_raw = absolute.to_string_lossy();
        if pattern_is_absolute
            && absolute_raw != raw
            && self.matches_pattern(&absolute_raw, pattern)
        {
            return true;
        }

        let config_base =
            std::path::absolute(&self.base_dir).unwrap_or_else(|_| self.base_dir.clone());
        if let Ok(relative) = absolute.strip_prefix(config_base) {
            let relative = relative.to_string_lossy();
            if relative != raw && self.matches_pattern(&relative, pattern) {
                return true;
            }
        }

        let Ok(canonical_file) = std::fs::canonicalize(file_path) else {
            return false;
        };
        if let Ok(canonical_base) = std::fs::canonicalize(&self.base_dir)
            && let Ok(relative) = canonical_file.strip_prefix(canonical_base)
            && self.matches_pattern(&relative.to_string_lossy(), pattern)
        {
            return true;
        }
        if !pattern_is_absolute {
            return false;
        }
        let canonical = canonical_file.to_string_lossy();
        canonical != raw && canonical != absolute_raw && self.matches_pattern(&canonical, pattern)
    }

    /// Mark a cop as unsupported
    pub fn mark_unsupported(&mut self, cop_name: &str) {
        self.unsupported_cops.insert(cop_name.to_string());
    }

    /// Get list of configured but unsupported cops
    pub fn get_unsupported_cops(&self) -> Vec<&String> {
        self.unsupported_cops.iter().collect()
    }

    /// Return configured cop/department names that neither the core registry nor
    /// a loaded extension provides.
    pub fn unrecognized_cop_names(&self) -> Vec<String> {
        let mut known = crate::cops::registry::registered_names()
            .into_iter()
            .map(str::to_string)
            .collect::<HashSet<_>>();
        known.extend(self.unsupported_cops.iter().cloned());

        let mut unrecognized = self
            .cops
            .keys()
            .filter(|name| {
                !known.contains(*name)
                    && !known
                        .iter()
                        .any(|cop_name| cop_name.starts_with(&format!("{name}/")))
            })
            .cloned()
            .collect::<Vec<_>>();
        unrecognized.sort();
        unrecognized
    }

    /// Remove config sections explicitly ignored by
    /// `--ignore-unrecognized-cops`.
    pub fn remove_cop_configs(&mut self, names: &[String]) {
        for name in names {
            self.cops.remove(name);
        }
    }

    /// Whether a setting came from project/inherited config instead of bundled defaults.
    pub fn is_cop_setting_configured(&self, cop_name: &str, setting: &str) -> bool {
        self.cops
            .get(cop_name)
            .is_some_and(|config| config.configured_keys.contains(setting))
    }

    pub fn rubocop_version_at_most(&self, major: u32, minor: u32) -> bool {
        self.rubocop_version
            .is_some_and(|(actual_major, actual_minor, _)| {
                (actual_major, actual_minor) <= (major, minor)
            })
    }

    pub fn rubocop_version_before(&self, major: u32, minor: u32, patch: u32) -> bool {
        self.rubocop_version
            .is_some_and(|actual| actual < (major, minor, patch))
    }

    fn supported_target_ruby_versions(&self) -> &[f64] {
        self.supported_target_ruby_versions
            .as_deref()
            .unwrap_or(SUPPORTED_TARGET_RUBY_VERSIONS)
    }

    /// Create a Config with a single cop's configuration from YAML value
    /// This is useful for testing where each test case has its own config.
    /// Also handles cross-cop config: if a key's value is a mapping and the key
    /// looks like a PascalCase cop short name, store it as a separate cop config
    /// under `{department}/{key}` using the primary cop's department.
    pub fn from_cop_toml(cop_name: &str, yaml_value: &serde_yaml::Value) -> Self {
        let mut config = Config::default();

        if yaml_value.is_null() || yaml_value.as_mapping().map_or(true, |m| m.is_empty()) {
            return config;
        }

        // Extract the department from the cop name (e.g., "Layout" from "Layout/SpaceAfterComma")
        let department = cop_name.split('/').next().unwrap_or("");

        // Look for cross-cop config entries: keys whose values are mappings
        // and look like PascalCase cop short names (e.g., "SpaceInsideBlockBraces")
        if let Some(mapping) = yaml_value.as_mapping() {
            for (key, val) in mapping {
                if let Some(key_str) = key.as_str() {
                    if val.is_mapping() {
                        if key_str == "AllCops" {
                            if let Ok(all_cops) = serde_yaml::from_value::<RawAllCops>(val.clone())
                            {
                                apply_raw_all_cops(&mut config.all_cops, all_cops);
                            }
                            continue;
                        }
                        // Full cop name with slash (e.g., "Layout/LineLength") - cross-department config
                        if key_str.contains('/') {
                            if let Ok(cross_config) = Self::parse_cop_config(val) {
                                config
                                    .cops
                                    .insert(canonical_cop_name(key_str).to_string(), cross_config);
                            }
                        }
                        // PascalCase short name (e.g., "SpaceInsideBlockBraces") - same department
                        else if is_pascal_case(key_str) && !department.is_empty() {
                            let cross_cop_name = format!("{}/{}", department, key_str);
                            if let Ok(cross_config) = Self::parse_cop_config(val) {
                                config.cops.insert(cross_cop_name, cross_config);
                            }
                        }
                    }
                }
            }
        }

        if let Ok(cop_config) = Self::parse_cop_config(yaml_value) {
            config
                .cops
                .insert(canonical_cop_name(cop_name).to_string(), cop_config);
        }

        config
    }
}

pub(crate) fn canonical_cop_name(name: &str) -> &str {
    match name {
        "Naming/PredicateName" | "Style/PredicateName" => "Naming/PredicatePrefix",
        _ => name,
    }
}

fn qualify_config_cop_name(
    name: &str,
    config: &Config,
    extension_defaults: &Config,
    source_path: Option<&Path>,
) -> Result<String, ConfigError> {
    if name.contains('/') {
        return Ok(name.to_string());
    }

    let mut matches = crate::cops::registry::registered_names()
        .into_iter()
        .map(str::to_string)
        .chain(config.unsupported_cops.iter().cloned())
        .chain(extension_defaults.unsupported_cops.iter().cloned())
        .filter(|candidate| candidate.rsplit('/').next() == Some(name))
        .collect::<Vec<_>>();
    matches.sort();
    matches.dedup();
    if matches.is_empty() {
        return Ok(name.to_string());
    }

    let source = source_path
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "configuration".to_string());
    eprintln!("{source}: Warning: no department given for {name}.");
    if matches.len() == 1 {
        return Ok(matches.pop().expect("one qualified cop name"));
    }

    Err(ConfigError::ValidationError(format!(
        "Ambiguous cop name `{name}` used in {source} needs department qualifier. Did you mean {}?",
        matches.join(" or ")
    )))
}

#[derive(Debug)]
struct RenamedCop {
    new_name: String,
    warning: bool,
}

#[derive(Debug, Default)]
struct CopObsoletion {
    renamed: HashMap<String, RenamedCop>,
    removed: HashSet<String>,
    split: HashSet<String>,
    extracted: HashMap<String, String>,
}

fn validate_obsolete_cop_names(
    raw: &RawConfig,
    base_dir: &Path,
    source_path: Option<&Path>,
) -> Result<(), ConfigError> {
    let candidates = raw
        .cops
        .keys()
        .filter(|name| {
            name.contains('/')
                && !crate::cops::registry::is_registered(name)
                && !is_loader_config_key(name)
        })
        .cloned()
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(());
    }

    let lookup = Config {
        base_dir: base_dir.to_path_buf(),
        ..Default::default()
    };
    let Some(rubocop_dir) = lookup.resolve_gem_path("rubocop") else {
        return Ok(());
    };
    let obsoletion = load_cop_obsoletion(&rubocop_dir)?;
    let source = source_path
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "configuration".to_string());
    let loaded_extensions = raw
        .require
        .iter()
        .chain(&raw.plugins)
        .filter_map(|extension| extension_gem_name(extension))
        .collect::<HashSet<_>>();

    for name in candidates {
        if let Some(rename) = obsoletion.renamed.get(&name) {
            let message = format!(
                "The `{name}` cop has been renamed to `{}`.\n(obsolete configuration found in {source}, please update it)",
                rename.new_name
            );
            if rename.warning {
                eprintln!("Warning: {message}");
            } else {
                return Err(ConfigError::ValidationError(message));
            }
        } else if obsoletion.removed.contains(&name) {
            return Err(ConfigError::ValidationError(format!(
                "The `{name}` cop has been removed.\n(obsolete configuration found in {source}, please update it)"
            )));
        } else if obsoletion.split.contains(&name) {
            return Err(ConfigError::ValidationError(format!(
                "The `{name}` cop has been split into multiple cops.\n(obsolete configuration found in {source}, please update it)"
            )));
        } else if let Some((_, gem)) = obsoletion.extracted.iter().find(|(pattern, _)| {
            pattern.as_str() == name
                || pattern
                    .strip_suffix("/*")
                    .and_then(|department| name.strip_prefix(department))
                    .is_some_and(|suffix| suffix.starts_with('/'))
        }) && !loaded_extensions.contains(gem)
        {
            return Err(ConfigError::ValidationError(format!(
                "The `{name}` cop has been extracted to the `{gem}` gem.\n(obsolete configuration found in {source}, please update it)"
            )));
        }
    }
    Ok(())
}

fn load_cop_obsoletion(rubocop_dir: &Path) -> Result<Arc<CopObsoletion>, ConfigError> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CopObsoletion>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(cached) = cache.lock().unwrap().get(rubocop_dir).cloned() {
        return Ok(cached);
    }

    let path = rubocop_dir.join("config/obsoletion.yml");
    let content = std::fs::read_to_string(&path)
        .map_err(|error| ConfigError::IoError(path.clone(), error.to_string()))?;
    let yaml: serde_yaml::Value = serde_yaml::from_str(&content)
        .map_err(|error| ConfigError::ParseError(error.to_string()))?;
    let mut obsoletion = CopObsoletion::default();

    if let Some(renamed) = yaml.get("renamed").and_then(serde_yaml::Value::as_mapping) {
        for (old_name, value) in renamed {
            let Some(old_name) = old_name.as_str() else {
                continue;
            };
            let (new_name, warning) = if let Some(new_name) = value.as_str() {
                (new_name, false)
            } else {
                let Some(mapping) = value.as_mapping() else {
                    continue;
                };
                let new_name = mapping.get("new_name").and_then(serde_yaml::Value::as_str);
                let warning =
                    mapping.get("severity").and_then(serde_yaml::Value::as_str) == Some("warning");
                let Some(new_name) = new_name else {
                    continue;
                };
                (new_name, warning)
            };
            obsoletion.renamed.insert(
                old_name.to_string(),
                RenamedCop {
                    new_name: new_name.to_string(),
                    warning,
                },
            );
        }
    }
    for (section, destination) in [
        ("removed", &mut obsoletion.removed),
        ("split", &mut obsoletion.split),
    ] {
        if let Some(mapping) = yaml.get(section).and_then(serde_yaml::Value::as_mapping) {
            destination.extend(
                mapping
                    .keys()
                    .filter_map(serde_yaml::Value::as_str)
                    .map(ToOwned::to_owned),
            );
        }
    }
    if let Some(mapping) = yaml
        .get("extracted")
        .and_then(serde_yaml::Value::as_mapping)
    {
        obsoletion
            .extracted
            .extend(mapping.iter().filter_map(|(name, gem)| {
                Some((name.as_str()?.to_string(), gem.as_str()?.to_string()))
            }));
    }

    let obsoletion = Arc::new(obsoletion);
    cache
        .lock()
        .unwrap()
        .insert(rubocop_dir.to_path_buf(), Arc::clone(&obsoletion));
    Ok(obsoletion)
}

fn validate_all_cops_enablement(
    all_cops: &AllCopsConfig,
    source_path: Option<&Path>,
) -> Result<(), ConfigError> {
    let source = source_path
        .map(|path| format!(" found in {}", path.display()))
        .unwrap_or_default();
    if all_cops.disabled_by_default == Some(true) && all_cops.enabled_by_default == Some(true) {
        return Err(ConfigError::ValidationError(
            "Cops cannot be both enabled by default and disabled by default".to_string(),
        ));
    }
    if let Some(value) = all_cops.new_cops.as_deref()
        && !matches!(value, "enable" | "disable" | "pending")
    {
        return Err(ConfigError::ValidationError(format!(
            "invalid {value} for `NewCops`{source}"
        )));
    }
    Ok(())
}

fn is_loader_config_key(name: &str) -> bool {
    matches!(
        name,
        "inherit_from" | "inherit_gem" | "inherit_mode" | "plugins" | "require"
    )
}

fn loader_extensions_enable_active_support(require: &[String], plugins: &[String]) -> bool {
    require
        .iter()
        .chain(plugins)
        .any(|name| matches!(name.as_str(), "rubocop-rails" | "rubocop/rails"))
}

fn extension_gem_name(extension: &str) -> Option<String> {
    if extension.starts_with("./")
        || extension.starts_with("../")
        || extension.starts_with('/')
        || extension.ends_with(".rb")
    {
        return None;
    }
    if let Some(component) = extension.strip_prefix("rubocop/") {
        if component.is_empty() || component.contains('/') {
            return None;
        }
        return Some(format!("rubocop-{}", component.replace('_', "-")));
    }
    Some(extension.replace('_', "-"))
}

fn is_remote_path(path: &str) -> bool {
    path.starts_with("http://") || path.starts_with("https://")
}

fn resolve_remote_inherit_from(base_url: &str, inherit_path: &str) -> String {
    if is_remote_path(inherit_path) {
        return inherit_path.to_string();
    }

    let inherit_path = inherit_path.strip_prefix("./").unwrap_or(inherit_path);
    if inherit_path.starts_with('/') {
        if let Some(scheme_pos) = base_url.find("://") {
            let host_start = scheme_pos + 3;
            let host_end = base_url[host_start..]
                .find('/')
                .map(|idx| host_start + idx)
                .unwrap_or(base_url.len());
            return format!("{}{}", &base_url[..host_end], inherit_path);
        }
    }

    let base_without_query = base_url.split(['?', '#']).next().unwrap_or(base_url);
    match base_without_query.rfind('/') {
        Some(idx) => format!("{}{}", &base_without_query[..idx + 1], inherit_path),
        None => inherit_path.to_string(),
    }
}

fn download_remote_config(url: &str, cache_root: &Path) -> Result<PathBuf, ConfigError> {
    let cache_path = remote_cache_path(url, cache_root);
    if remote_cache_valid(&cache_path) {
        return Ok(cache_path);
    }

    download_remote_config_to(url, &cache_path)?;
    Ok(cache_path)
}

fn remote_cache_valid(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = metadata.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age <= Duration::from_secs(24 * 60 * 60))
}

fn download_remote_config_to(url: &str, cache_path: &Path) -> Result<(), ConfigError> {
    let script = r##"
require 'fileutils'
require 'net/http'
require 'time'
require 'uri'

def fetch_config(uri, cache_path, limit)
  raise ArgumentError, 'HTTP redirect too deep' if limit <= 0

  http = Net::HTTP.new(uri.hostname, uri.port)
  http.use_ssl = uri.is_a?(URI::HTTPS)
  request = Net::HTTP::Get.new(uri.request_uri)
  request.basic_auth(uri.user, uri.password) if uri.user
  request['If-Modified-Since'] = File.mtime(cache_path).httpdate if File.exist?(cache_path)

  response = http.request(request)
  case response
  when Net::HTTPSuccess
    response.body
  when Net::HTTPNotModified
    nil
  when Net::HTTPRedirection
    fetch_config(URI.join(uri.to_s, response['location']), cache_path, limit - 1)
  else
    response.error!
  end
end

uri = URI.parse(ARGV.fetch(0))
path = ARGV.fetch(1)
temporary = nil
begin
  body = fetch_config(uri, path, 10)
  if body
    FileUtils.mkdir_p(File.dirname(path))
    temporary = "#{path}.#{$$}.tmp"
    File.binwrite(temporary, body)
    File.rename(temporary, path)
  end
rescue SocketError => e
  raise unless File.exist?(path)
ensure
  FileUtils.rm_f(temporary) if temporary
end
"##;

    let output = std::process::Command::new("ruby")
        .arg("-e")
        .arg(script)
        .arg(url)
        .arg(cache_path)
        .output()
        .map_err(|e| ConfigError::RemoteError(redact_remote_url(url), e.to_string()))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(ConfigError::RemoteError(
        redact_remote_url(url),
        redact_remote_message(url, &stderr),
    ))
}

fn redact_remote_url(url: &str) -> String {
    let Some((userinfo, authority_start)) = remote_userinfo(url) else {
        return url.to_string();
    };
    format!(
        "{}{}",
        &url[..authority_start],
        &url[authority_start + userinfo.len() + 1..]
    )
}

fn redact_remote_message(url: &str, message: &str) -> String {
    let Some((userinfo, _)) = remote_userinfo(url) else {
        return message.to_string();
    };
    message.replace(userinfo, "[REDACTED]")
}

fn remote_userinfo(url: &str) -> Option<(&str, usize)> {
    let Some(scheme_end) = url.find("://") else {
        return None;
    };
    let authority_start = scheme_end + 3;
    let authority_end = url[authority_start..]
        .find(['/', '?', '#'])
        .map(|offset| authority_start + offset)
        .unwrap_or(url.len());
    let authority = &url[authority_start..authority_end];
    let at = authority.rfind('@')?;
    Some((&authority[..at], authority_start))
}

fn remote_cache_path(url: &str, cache_root: &Path) -> PathBuf {
    let hash = format!("{:x}", md5::compute(url));
    let stem = remote_cache_stem(url);
    cache_root.join(format!("{stem}-{hash}.yml"))
}

fn remote_cache_root_for(raw: &RawConfig) -> PathBuf {
    if let Some(path) = std::env::var_os("RUBOCOP_CACHE_ROOT") {
        return PathBuf::from(path).join("rubocop_cache");
    }
    if let Some(path) = raw
        .all_cops
        .as_ref()
        .and_then(|all_cops| all_cops.cache_root_directory.as_deref())
    {
        return PathBuf::from(path).join("rubocop_cache");
    }

    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join(process_uid()).join("rubocop_cache");
    }

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|path| std::fs::canonicalize(&path).unwrap_or(path))
        .unwrap_or_else(std::env::temp_dir);
    home.join(".cache").join("rubocop_cache")
}

fn process_uid() -> String {
    #[cfg(unix)]
    {
        if let Ok(output) = std::process::Command::new("id").arg("-u").output()
            && output.status.success()
        {
            return String::from_utf8_lossy(&output.stdout).trim().to_string();
        }
    }
    "0".to_string()
}

fn remote_cache_stem(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.find("://").map_or(path, |scheme_end| {
        path[scheme_end + 3..]
            .find('/')
            .map_or("", |slash| &path[scheme_end + 3 + slash..])
    });
    let name = path.rsplit('/').next().unwrap_or("");
    let lower = name.to_ascii_lowercase();
    let name = if lower.ends_with(".yaml") {
        &name[..name.len() - 5]
    } else if lower.ends_with(".yml") {
        &name[..name.len() - 4]
    } else {
        name
    };
    String::from_utf8_lossy(&name.as_bytes()[..name.len().min(217)]).into_owned()
}

fn has_glob_metachar(path: &str) -> bool {
    path.contains('*') || path.contains('{') || path.contains('[') || path.contains('?')
}

fn rewrite_include_list(includes: &mut [String], inherited_dir: &Path, derived_dir: &Path) {
    for include in includes {
        if Path::new(include).is_absolute() || is_remote_path(include) {
            continue;
        }
        let rewritten = relative_path_string(&inherited_dir.join(include.as_str()), derived_dir);
        *include = rewritten;
    }
}

fn relative_path_string(path: &Path, base: &Path) -> String {
    relative_path(path, base)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn relative_path(path: &Path, base: &Path) -> PathBuf {
    let path_components = normalized_components(path);
    let base_components = normalized_components(base);
    let mut common = 0;

    while common < path_components.len()
        && common < base_components.len()
        && path_components[common] == base_components[common]
    {
        common += 1;
    }

    let mut result = PathBuf::new();
    for _ in common..base_components.len() {
        result.push("..");
    }
    for component in &path_components[common..] {
        result.push(component);
    }

    if result.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        result
    }
}

fn normalized_components(path: &Path) -> Vec<String> {
    use std::path::Component;

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };

    let mut components = Vec::new();
    for component in absolute.components() {
        match component {
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                components.pop();
            }
            Component::Normal(value) => components.push(value.to_string_lossy().into_owned()),
        }
    }
    components
}

/// Check if a string looks like a PascalCase cop short name
/// (starts with uppercase, contains at least one lowercase, no slashes)
fn is_pascal_case(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_uppercase() => {}
        _ => return false,
    }
    // Must contain at least one lowercase letter and no slashes
    s.chars().any(|c| c.is_ascii_lowercase()) && !s.contains('/')
}

impl CopConfig {
    fn merge(&mut self, other: &CopConfig, root_mode: &InheritMode) {
        let base_mode = self.inherit_mode.clone();
        let derived_mode = other.inherit_mode.clone();
        let section_root_mode = derived_mode.as_ref().unwrap_or(root_mode);
        let unions = |key: &str| {
            should_union_setting(
                key,
                [
                    derived_mode.as_ref(),
                    base_mode.as_ref(),
                    Some(section_root_mode),
                ],
            )
        };

        if other.enabled_configured {
            self.enabled = other.enabled;
            self.enabled_pending = other.enabled_pending;
            self.enabled_configured = true;
        }
        if other.exclude_present {
            merge_present_vec_setting(&mut self.exclude, &other.exclude, unions("Exclude"));
            self.exclude_present = true;
        }
        if other.include_present {
            merge_present_vec_setting(&mut self.include, &other.include, unions("Include"));
            self.include_present = true;
        }
        if other.severity.is_some() {
            self.severity = other.severity.clone();
        }
        if other.enforced_style.is_some() {
            self.enforced_style = other.enforced_style.clone();
        }
        if other.max.is_some() {
            self.max = other.max;
        }
        if other.allow_safe_assignment.is_some() {
            self.allow_safe_assignment = other.allow_safe_assignment;
        }
        if other.count_comments.is_some() {
            self.count_comments = other.count_comments;
        }
        merge_raw_settings(
            &mut self.raw,
            &other.raw,
            section_root_mode,
            derived_mode.as_ref(),
            base_mode.as_ref(),
        );
        self.inherit_mode = self
            .raw
            .get("inherit_mode")
            .and_then(parse_inherit_mode_value);
        self.configured_keys
            .extend(other.configured_keys.iter().cloned());
        set_raw_vec(
            &mut self.raw,
            "Exclude",
            &self.exclude,
            self.exclude_present,
        );
        set_raw_vec(
            &mut self.raw,
            "Include",
            &self.include,
            self.include_present,
        );
    }
}

fn parse_inherit_mode_value(value: &serde_yaml::Value) -> Option<InheritMode> {
    serde_yaml::from_value(value.clone()).ok()
}

fn merge_inherit_mode(base: &mut Option<InheritMode>, derived: &Option<InheritMode>) {
    let Some(derived) = derived else {
        return;
    };
    let Some(base) = base else {
        *base = Some(derived.clone());
        return;
    };
    if derived.merge.is_some() {
        base.merge = derived.merge.clone();
    }
    if derived.override_.is_some() {
        base.override_ = derived.override_.clone();
    }
}

fn inherit_mode_decision(mode: &InheritMode, key: &str) -> Option<bool> {
    if mode
        .override_
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|item| item == key)
    {
        Some(false)
    } else if mode
        .merge
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|item| item == key)
    {
        Some(true)
    } else {
        None
    }
}

fn should_union_setting<'a>(
    key: &str,
    modes: impl IntoIterator<Item = Option<&'a InheritMode>>,
) -> bool {
    modes
        .into_iter()
        .flatten()
        .find_map(|mode| inherit_mode_decision(mode, key))
        .unwrap_or(false)
}

fn merge_present_vec_setting(existing: &mut Vec<String>, incoming: &[String], union: bool) {
    if union {
        for item in incoming {
            if !existing.contains(item) {
                existing.push(item.clone());
            }
        }
    } else {
        *existing = incoming.to_vec();
    }
}

fn merge_base_vec_setting(
    derived: &mut Vec<String>,
    derived_present: &mut bool,
    base: &[String],
    base_present: bool,
    union: bool,
) {
    if !base_present {
        return;
    }
    if *derived_present {
        if union {
            let mut merged = base.to_vec();
            for item in derived.iter() {
                if !merged.contains(item) {
                    merged.push(item.clone());
                }
            }
            *derived = merged;
        }
    } else {
        *derived = base.to_vec();
        *derived_present = true;
    }
}

fn merge_raw_settings(
    base: &mut HashMap<String, serde_yaml::Value>,
    derived: &HashMap<String, serde_yaml::Value>,
    root_mode: &InheritMode,
    derived_mode: Option<&InheritMode>,
    base_mode: Option<&InheritMode>,
) {
    for (key, derived_value) in derived {
        let Some(base_value) = base.get_mut(key) else {
            base.insert(key.clone(), derived_value.clone());
            continue;
        };

        if let (
            serde_yaml::Value::Mapping(base_mapping),
            serde_yaml::Value::Mapping(derived_mapping),
        ) = (&mut *base_value, derived_value)
        {
            merge_yaml_mappings(base_mapping, derived_mapping, root_mode);
            continue;
        }

        let has_array = base_value.is_sequence() || derived_value.is_sequence();
        if has_array && should_union_setting(key, [derived_mode, base_mode, Some(root_mode)]) {
            *base_value = union_yaml_values(base_value, derived_value);
        } else {
            *base_value = derived_value.clone();
        }
    }
}

fn merge_yaml_mappings(
    base: &mut serde_yaml::Mapping,
    derived: &serde_yaml::Mapping,
    root_mode: &InheritMode,
) {
    let derived_mode = mapping_inherit_mode(derived);
    let base_mode = mapping_inherit_mode(base);
    for (key, derived_value) in derived {
        let Some(base_value) = base.get_mut(key) else {
            base.insert(key.clone(), derived_value.clone());
            continue;
        };

        if let (
            serde_yaml::Value::Mapping(base_mapping),
            serde_yaml::Value::Mapping(derived_mapping),
        ) = (&mut *base_value, derived_value)
        {
            merge_yaml_mappings(base_mapping, derived_mapping, root_mode);
            continue;
        }

        let key_name = key.as_str().unwrap_or_default();
        let has_array = base_value.is_sequence() || derived_value.is_sequence();
        if has_array
            && should_union_setting(
                key_name,
                [derived_mode.as_ref(), base_mode.as_ref(), Some(root_mode)],
            )
        {
            *base_value = union_yaml_values(base_value, derived_value);
        } else {
            *base_value = derived_value.clone();
        }
    }
}

fn mapping_inherit_mode(mapping: &serde_yaml::Mapping) -> Option<InheritMode> {
    mapping
        .get("inherit_mode")
        .and_then(parse_inherit_mode_value)
}

fn union_yaml_values(base: &serde_yaml::Value, derived: &serde_yaml::Value) -> serde_yaml::Value {
    let mut values = match base {
        serde_yaml::Value::Sequence(values) => values.clone(),
        value => vec![value.clone()],
    };
    let incoming = match derived {
        serde_yaml::Value::Sequence(values) => values.clone(),
        value => vec![value.clone()],
    };
    for value in incoming {
        if !values.contains(&value) {
            values.push(value);
        }
    }
    serde_yaml::Value::Sequence(values)
}

fn set_raw_vec(
    raw: &mut HashMap<String, serde_yaml::Value>,
    key: &str,
    values: &[String],
    present: bool,
) {
    if !present {
        raw.remove(key);
        return;
    }

    raw.insert(
        key.to_string(),
        serde_yaml::Value::Sequence(
            values
                .iter()
                .map(|value| serde_yaml::Value::String(value.clone()))
                .collect(),
        ),
    );
}

fn display_excludes(value: &serde_yaml::Value, base_dir: &Path) -> serde_yaml::Value {
    fn absolute(value: &serde_yaml::Value, base_dir: &Path) -> serde_yaml::Value {
        let Some(path) = value.as_str() else {
            return value.clone();
        };
        if Path::new(path).is_absolute() || path.starts_with('^') || path.starts_with("(?") {
            return value.clone();
        }
        serde_yaml::Value::String(base_dir.join(path).to_string_lossy().into_owned())
    }

    match value {
        serde_yaml::Value::Sequence(values) => serde_yaml::Value::Sequence(
            values
                .iter()
                .map(|value| absolute(value, base_dir))
                .collect(),
        ),
        value => absolute(value, base_dir),
    }
}

fn resolve_target_ruby_version(base_dir: &Path, configured: Option<f64>, supported: &[f64]) -> f64 {
    std::env::var("RUBOCOP_TARGET_RUBY_VERSION")
        .ok()
        .and_then(|value| parse_env_ruby_version(&value))
        .or(configured)
        .or_else(|| detect_target_ruby_version(base_dir, supported))
        .unwrap_or(DEFAULT_TARGET_RUBY_VERSION)
}

fn detect_target_ruby_version(base_dir: &Path, supported: &[f64]) -> Option<f64> {
    detect_gemspec_required_ruby_version(base_dir, supported)
        .or_else(|| find_file_upwards(base_dir, ".ruby-version", detect_ruby_version_file))
        .or_else(|| find_file_upwards(base_dir, "mise.toml", detect_mise_version))
        .or_else(|| find_file_upwards(base_dir, ".tool-versions", detect_tool_versions))
        .or_else(|| {
            find_file_upwards(base_dir, "Gemfile.lock", detect_bundler_lock_version)
                .or_else(|| find_file_upwards(base_dir, "gems.locked", detect_bundler_lock_version))
        })
}

fn validate_target_ruby_version(
    version: f64,
    supported_versions: &[f64],
) -> Result<(), ConfigError> {
    if supported_versions.contains(&version) {
        return Ok(());
    }
    let supported = supported_versions
        .iter()
        .map(|version| format!("{version:.1}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(ConfigError::TargetRubyError(format!(
        "RuboCop found unknown Ruby version {version:?}.\nSupported versions: {supported}"
    )))
}

fn find_file_upwards(
    base_dir: &Path,
    filename: &str,
    detector: fn(&Path) -> Option<f64>,
) -> Option<f64> {
    let mut dir = base_dir.to_path_buf();
    loop {
        let path = dir.join(filename);
        if path.is_file() {
            return detector(&path);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn detect_tool_versions(path: &Path) -> Option<f64> {
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        if let Some(version) = line.strip_prefix("ruby ") {
            return parse_anchored_ruby_version(version);
        }
    }
    None
}

fn detect_ruby_version_file(path: &Path) -> Option<f64> {
    let content = std::fs::read_to_string(path).ok()?;
    let content = content.strip_prefix("ruby-").unwrap_or(&content);
    parse_anchored_ruby_version(content)
}

fn detect_mise_version(path: &Path) -> Option<f64> {
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        let Some(version) = line.strip_prefix("ruby = \"") else {
            continue;
        };
        return parse_anchored_ruby_version(version);
    }
    None
}

fn detect_bundler_lock_version(path: &Path) -> Option<f64> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut in_ruby_version = false;
    for line in content.lines() {
        if line.trim().split_whitespace().eq(["RUBY", "VERSION"]) {
            in_ruby_version = true;
            continue;
        }
        if !in_ruby_version {
            continue;
        }
        let trimmed = line.trim();
        let Some(version) = trimmed.strip_prefix("ruby ") else {
            continue;
        };
        let Some((version, suffix)) = parse_anchored_ruby_version_with_rest(version) else {
            continue;
        };
        if !suffix
            .chars()
            .all(|ch| ch.is_ascii_digit() || matches!(ch, 'p' | '.'))
        {
            continue;
        }
        return Some(version);
    }
    None
}

fn detect_gemspec_required_ruby_version(base_dir: &Path, supported: &[f64]) -> Option<f64> {
    let mut dir = base_dir.to_path_buf();
    loop {
        let candidates = std::fs::read_dir(&dir)
            .ok()?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("gemspec"))
            .collect::<Vec<_>>();
        if candidates.len() == 1 {
            return detect_gemspec_file_version(&candidates[0], supported);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn detect_gemspec_file_version(path: &Path, supported: &[f64]) -> Option<f64> {
    let source = std::fs::read_to_string(path).ok()?;
    let result = ruby_prism::parse(source.as_bytes());
    if result.errors().next().is_some() {
        return None;
    }
    let mut visitor = GemspecTargetVisitor {
        requirements: None,
        found: false,
    };
    visitor.visit(&result.node());
    let requirements = visitor.requirements?;
    supported.iter().copied().find(|version| {
        let mut candidate = Version::parse(&format!("{version:.1}")).unwrap();
        candidate.0.push(99);
        requirements
            .iter()
            .all(|requirement| requirement.matches(&candidate))
    })
}

fn parse_env_ruby_version(raw: &str) -> Option<f64> {
    let raw = raw.trim_start();
    let bytes = raw.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut has_digits = false;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        has_digits = true;
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            has_digits = true;
            end += 1;
        }
    }
    if !has_digits {
        return Some(0.0);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let exponent = end;
        end += 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let digits = end;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if end == digits {
            end = exponent;
        }
    }
    Some(raw[..end].parse::<f64>().unwrap_or(0.0))
}

fn parse_anchored_ruby_version(raw: &str) -> Option<f64> {
    parse_anchored_ruby_version_with_rest(raw).map(|(version, _)| version)
}

fn parse_anchored_ruby_version_with_rest(raw: &str) -> Option<(f64, &str)> {
    let (major, rest) = take_digits(raw)?;
    let rest = rest.strip_prefix('.')?;
    let (minor, rest) = take_digits(rest)?;
    Some((major as f64 + minor as f64 / 10.0, rest))
}

fn take_digits(raw: &str) -> Option<(u32, &str)> {
    let end = raw
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(raw.len());
    if end == 0 {
        return None;
    }
    Some((raw[..end].parse().ok()?, &raw[end..]))
}

#[derive(Debug)]
struct Version(Vec<u32>);

impl Version {
    fn parse(raw: &str) -> Option<Self> {
        let value = raw.trim();
        if value.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for component in value.split('.') {
            let Some((number, suffix)) = take_digits(component) else {
                if !parts.is_empty()
                    && component
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphabetic)
                {
                    break;
                }
                return None;
            };
            parts.push(number);
            if !suffix.is_empty() {
                break;
            }
        }
        Some(Self(parts))
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let len = self.0.len().max(other.0.len());
        (0..len)
            .map(|index| {
                self.0
                    .get(index)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&other.0.get(index).copied().unwrap_or(0))
            })
            .find(|ordering| !ordering.is_eq())
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

enum RequirementOperator {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    Pessimistic,
}

struct VersionRequirement {
    operator: RequirementOperator,
    version: Version,
}

impl VersionRequirement {
    fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let (operator, version) = [
            ("~>", RequirementOperator::Pessimistic),
            (">=", RequirementOperator::GreaterEqual),
            ("<=", RequirementOperator::LessEqual),
            ("!=", RequirementOperator::NotEqual),
            (">", RequirementOperator::Greater),
            ("<", RequirementOperator::Less),
            ("=", RequirementOperator::Equal),
        ]
        .into_iter()
        .find_map(|(prefix, operator)| {
            raw.strip_prefix(prefix)
                .map(|version| (operator, version.trim()))
        })
        .unwrap_or((RequirementOperator::Equal, raw));
        Some(Self {
            operator,
            version: Version::parse(version)?,
        })
    }

    fn matches(&self, candidate: &Version) -> bool {
        use std::cmp::Ordering::{Equal, Greater, Less};
        match self.operator {
            RequirementOperator::Equal => candidate.compare(&self.version) == Equal,
            RequirementOperator::NotEqual => candidate.compare(&self.version) != Equal,
            RequirementOperator::Greater => candidate.compare(&self.version) == Greater,
            RequirementOperator::GreaterEqual => candidate.compare(&self.version) != Less,
            RequirementOperator::Less => candidate.compare(&self.version) == Less,
            RequirementOperator::LessEqual => candidate.compare(&self.version) != Greater,
            RequirementOperator::Pessimistic => {
                if candidate.compare(&self.version) == Less {
                    return false;
                }
                let mut upper = self.version.0.clone();
                let bump = upper.len().saturating_sub(2);
                upper.truncate(bump + 1);
                upper[bump] += 1;
                candidate.compare(&Version(upper)) == Less
            }
        }
    }
}

struct GemspecTargetVisitor {
    requirements: Option<Vec<VersionRequirement>>,
    found: bool,
}

impl GemspecTargetVisitor {
    fn extract_string(node: &Node<'_>, allow_freeze: bool) -> Option<(String, bool)> {
        if let Some(string) = node.as_string_node() {
            return Some((
                String::from_utf8_lossy(string.unescaped()).into_owned(),
                false,
            ));
        }
        if allow_freeze {
            let call = node.as_call_node()?;
            if call.name().as_slice() == b"freeze" && call.arguments().is_none() {
                let (value, _) = Self::extract_string(&call.receiver()?, false)?;
                return Some((value, true));
            }
        }
        None
    }

    fn extract_strings<'pr>(
        nodes: impl Iterator<Item = Node<'pr>>,
        allow_freeze: bool,
    ) -> Option<Vec<String>> {
        let values = nodes
            .map(|node| Self::extract_string(&node, allow_freeze))
            .collect::<Option<Vec<_>>>()?;
        if values
            .first()
            .is_some_and(|(_, frozen)| values.iter().any(|(_, other)| other != frozen))
        {
            return None;
        }
        Some(values.into_iter().map(|(value, _)| value).collect())
    }

    fn extract_requirements(node: &Node<'_>) -> Option<Vec<VersionRequirement>> {
        let values = if let Some(string) = node.as_string_node() {
            vec![String::from_utf8_lossy(string.unescaped()).into_owned()]
        } else if let Some(array) = node.as_array_node() {
            Self::extract_strings(array.elements().iter(), false)?
        } else {
            let call = node.as_call_node()?;
            if call.name().as_slice() != b"new" {
                return None;
            }
            let receiver = call.receiver()?;
            if !Self::is_gem_requirement(&receiver) {
                return None;
            }
            let arguments = call.arguments()?;
            let args = arguments.arguments().iter().collect::<Vec<_>>();
            if args.len() == 1 {
                if let Some(array) = args[0].as_array_node() {
                    Self::extract_strings(array.elements().iter(), true)?
                } else {
                    Self::extract_strings(args.into_iter(), true)?
                }
            } else {
                Self::extract_strings(args.into_iter(), true)?
            }
        };
        values
            .iter()
            .map(|value| VersionRequirement::parse(value))
            .collect()
    }

    fn is_gem_requirement(node: &Node<'_>) -> bool {
        let Some(path) = node.as_constant_path_node() else {
            return false;
        };
        if path
            .name()
            .is_none_or(|name| name.as_slice() != b"Requirement")
        {
            return false;
        }
        let Some(parent) = path.parent() else {
            return false;
        };
        if let Some(gem) = parent.as_constant_read_node() {
            return gem.name().as_slice() == b"Gem";
        }
        parent.as_constant_path_node().is_some_and(|gem| {
            gem.parent().is_none() && gem.name().is_some_and(|name| name.as_slice() == b"Gem")
        })
    }
}

impl<'pr> Visit<'pr> for GemspecTargetVisitor {
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        if !self.found && node.name().as_slice() == b"required_ruby_version=" {
            self.found = true;
            self.requirements = node
                .arguments()
                .and_then(|arguments| arguments.arguments().iter().next())
                .and_then(|argument| Self::extract_requirements(&argument));
            return;
        }
        ruby_prism::visit_call_node(self, node);
    }
}

/// Errors that can occur during config parsing
#[derive(Debug)]
pub enum ConfigError {
    IoError(PathBuf, String),
    ParseError(String),
    ErbError(PathBuf, String),
    GemError(String),
    RemoteError(String, String),
    TargetRubyError(String),
    ValidationError(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::IoError(path, err) => {
                write!(f, "Failed to read config file {:?}: {}", path, err)
            }
            ConfigError::ParseError(err) => {
                write!(f, "Failed to parse config: {}", err)
            }
            ConfigError::ErbError(path, err) => {
                write!(
                    f,
                    "Failed to evaluate ERB in config file {:?}: {}",
                    path, err
                )
            }
            ConfigError::GemError(err) => write!(f, "{err}"),
            ConfigError::RemoteError(url, err) => {
                write!(f, "Failed to download remote config {}: {}", url, err)
            }
            ConfigError::TargetRubyError(err) => f.write_str(err),
            ConfigError::ValidationError(err) => f.write_str(err),
        }
    }
}

impl std::error::Error for ConfigError {}

/// List of all supported cop names
pub const SUPPORTED_COPS: &[&str] = &[
    "Layout/LeadingCommentSpace",
    "Layout/LineLength",
    "Layout/SpaceAfterComma",
    "Layout/TrailingEmptyLines",
    "Layout/TrailingWhitespace",
    "Lint/AssignmentInCondition",
    "Lint/Debugger",
    "Lint/DuplicateMethods",
    "Lint/LiteralInInterpolation",
    "Lint/RedundantTypeConversion",
    "Metrics/BlockLength",
    "Metrics/ClassLength",
    "Metrics/MethodLength",
    "Naming/PredicateMethod",
    "Style/AccessModifierDeclarations",
    "Style/AutoResourceCleanup",
    "Style/ConditionalAssignment",
    "Style/FormatStringToken",
    "Style/FrozenStringLiteralComment",
    "Style/HashSyntax",
    "Style/MethodCalledOnDoEndBlock",
    "Style/MutableConstant",
    "Style/NegativeArrayIndex",
    "Style/NumericLiterals",
    "Style/RaiseArgs",
    "Style/RescueStandardError",
    "Style/SafeNavigation",
    "Style/Semicolon",
    "Style/StringLiterals",
    "Style/StringMethods",
];

/// Check if a cop name is supported
pub fn is_supported_cop(name: &str) -> bool {
    SUPPORTED_COPS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_config() {
        let yaml = r#"
AllCops:
  Exclude:
    - 'vendor/**/*'
    - 'db/schema.rb'

Style/HashSyntax:
  EnforcedStyle: ruby19_no_mixed_keys

Metrics/BlockLength:
  Max: 50
  Exclude:
    - 'spec/**/*'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert_eq!(config.all_cops.exclude.len(), 2);
        assert!(config.all_cops.exclude.contains(&"vendor/**/*".to_string()));

        let hash_syntax = config.cops.get("Style/HashSyntax").unwrap();
        assert_eq!(
            hash_syntax.enforced_style,
            Some("ruby19_no_mixed_keys".to_string())
        );

        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(block_length.max, Some(50));
        assert!(block_length.exclude.contains(&"spec/**/*".to_string()));
    }

    #[test]
    fn test_parse_scalar_include_exclude() {
        let yaml = r#"
AllCops:
  Include: '**/*.rb'
  Exclude: 'vendor/**/*'

Metrics/BlockLength:
  Include: 'app/**/*.rb'
  Exclude: 'spec/**/*'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert_eq!(config.all_cops.include, vec!["**/*.rb"]);
        assert_eq!(config.all_cops.exclude, vec!["vendor/**/*"]);

        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(block_length.include, vec!["app/**/*.rb"]);
        assert_eq!(block_length.exclude, vec!["spec/**/*"]);
    }

    #[test]
    fn test_safe_autocorrect_uses_rubocop_default_and_effective_override() {
        let default_config = Config::default();
        assert!(!default_config.is_safe_autocorrect("Lint/AssignmentInCondition"));
        assert!(!default_config.is_safe_autocorrect("Naming/MemoizedInstanceVariableName"));
        assert!(default_config.is_safe_autocorrect("Style/RedundantReturn"));

        let yaml = r#"
Lint/AssignmentInCondition:
  SafeAutoCorrect: true

Style/RedundantReturn:
  Safe: false

Naming/MemoizedInstanceVariableName:
  Safe: true
"#;
        let overridden = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        assert!(overridden.is_safe_autocorrect("Lint/AssignmentInCondition"));
        assert!(!overridden.is_safe_autocorrect("Style/RedundantReturn"));
        assert!(overridden.is_safe_autocorrect("Naming/MemoizedInstanceVariableName"));
    }

    #[test]
    fn test_parse_target_ruby_version_string() {
        let yaml = r#"
AllCops:
  TargetRubyVersion: "3.3"
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert_eq!(config.all_cops.target_ruby_version, Some(3.3));
    }

    #[test]
    fn test_detect_target_ruby_version_from_gemspec() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_target_ruby_gemspec");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        fs::write(temp_dir.join(".rubocop.yml"), "AllCops: {}\n").unwrap();
        fs::write(
            temp_dir.join("example.gemspec"),
            r#"Gem::Specification.new do |s|
  s.required_ruby_version = ">= 3.3.1"
end
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        assert_eq!(config.all_cops.target_ruby_version, Some(3.3));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn target_ruby_discovery_uses_rubocop_source_precedence() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_target_precedence_{}",
            std::process::id()
        ));
        let nested = temp_dir.join("lib");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            temp_dir.join("example.gemspec"),
            "spec.required_ruby_version = Gem::Requirement.new(\">= 3.2\", \"< 4\")\n",
        )
        .unwrap();
        fs::write(nested.join(".ruby-version"), "ruby-3.4.1\n").unwrap();
        fs::write(nested.join("mise.toml"), "ruby = \"3.3.7\"\n").unwrap();
        fs::write(nested.join(".tool-versions"), "ruby 3.1.6\n").unwrap();
        fs::write(
            nested.join("Gemfile.lock"),
            "RUBY VERSION\n   ruby 3.0.7p220\n",
        )
        .unwrap();

        assert_eq!(
            detect_target_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.2)
        );
        assert_eq!(
            resolve_target_ruby_version(&nested, Some(4.0), SUPPORTED_TARGET_RUBY_VERSIONS),
            4.0
        );

        fs::remove_file(temp_dir.join("example.gemspec")).unwrap();
        assert_eq!(
            detect_target_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.4)
        );
        fs::remove_file(nested.join(".ruby-version")).unwrap();
        assert_eq!(
            detect_target_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.3)
        );
        fs::remove_file(nested.join("mise.toml")).unwrap();
        assert_eq!(
            detect_target_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.1)
        );
        fs::remove_file(nested.join(".tool-versions")).unwrap();
        assert_eq!(
            detect_target_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.0)
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn target_ruby_gemspec_discovery_skips_ambiguous_directories() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_target_ambiguous_gemspec_{}",
            std::process::id()
        ));
        let nested = temp_dir.join("packages/example");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            temp_dir.join("root.gemspec"),
            "spec.required_ruby_version = [\">= 3.3\", \"< 4.0\"]\n",
        )
        .unwrap();
        fs::write(
            nested.join("one.gemspec"),
            "spec.required_ruby_version = \">= 2.7\"\n",
        )
        .unwrap();
        fs::write(
            nested.join("two.gemspec"),
            "spec.required_ruby_version = \">= 3.4\"\n",
        )
        .unwrap();

        assert_eq!(
            detect_gemspec_required_ruby_version(&nested, SUPPORTED_TARGET_RUBY_VERSIONS),
            Some(3.3)
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn target_ruby_gemspec_supports_rubocop_requirement_shapes() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_target_requirement_shapes_{}",
            std::process::id()
        ));
        let path = temp_dir.join("example.gemspec");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        for (source, expected) in [
            ("spec.required_ruby_version = \">= 3.2.1\"\n", Some(3.2)),
            (
                "spec.required_ruby_version = [\">= 3.3\", \"< 4\"]\n",
                Some(3.3),
            ),
            (
                "spec.required_ruby_version = Gem::Requirement.new(\">= 3.4\".freeze)\n",
                Some(3.4),
            ),
            (
                "spec.required_ruby_version = Gem::Requirement.new([\"~> 3.2\".freeze])\n",
                Some(3.2),
            ),
            (
                "spec.required_ruby_version = ::Gem::Requirement.new(\">= 3.3\")\n",
                Some(3.3),
            ),
            (
                "spec.required_ruby_version = \">= 3.4.0.preview1\"\n",
                Some(3.4),
            ),
            ("spec.required_ruby_version = []\n", Some(2.0)),
        ] {
            fs::write(&path, source).unwrap();
            assert_eq!(
                detect_gemspec_file_version(&path, SUPPORTED_TARGET_RUBY_VERSIONS),
                expected,
                "{source}"
            );
        }

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn target_ruby_version_file_patterns_match_rubocop() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_target_patterns_{}",
            std::process::id()
        ));
        let path = temp_dir.join("version");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(&path, " ruby-3.4.1\n").unwrap();
        assert_eq!(detect_ruby_version_file(&path), None);
        fs::write(&path, "ruby-3.4.1\n").unwrap();
        assert_eq!(detect_ruby_version_file(&path), Some(3.4));
        fs::write(&path, "  RUBY VERSION  \n  ruby 3.3.6p108  \n").unwrap();
        assert_eq!(detect_bundler_lock_version(&path), Some(3.3));
        fs::write(&path, "RUBY VERSION\n  ruby 3.3.6p108 (jruby 9.4.12.1)\n").unwrap();
        assert_eq!(detect_bundler_lock_version(&path), None);
        assert_eq!(parse_env_ruby_version("nonsense"), Some(0.0));
        assert_eq!(parse_env_ruby_version("3.4preview"), Some(3.4));
        assert_eq!(parse_env_ruby_version("3.4.2"), Some(3.4));
        assert_eq!(parse_env_ruby_version("+.5e1"), Some(5.0));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn target_ruby_supported_versions_come_from_active_rubocop() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_target_supported_versions_{}",
            std::process::id()
        ));
        let lib = temp_dir.join("lib/rubocop");
        let gemspec = temp_dir.join("example.gemspec");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&lib).unwrap();
        fs::write(
            lib.join("target_ruby.rb"),
            "KNOWN_RUBIES = [2.7, 3.0, 3.1, 3.2, 3.3].freeze\n",
        )
        .unwrap();
        fs::write(&gemspec, "spec.required_ruby_version = \">= 3.4\"\n").unwrap();

        let supported = target_ruby_versions_from_gem_dir(&temp_dir).unwrap();
        assert_eq!(supported, vec![2.7, 3.0, 3.1, 3.2, 3.3]);
        assert_eq!(detect_gemspec_file_version(&gemspec, &supported), None);
        assert!(validate_target_ruby_version(3.4, &supported).is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_default_all_cops_include_matches_common_ruby_files() {
        let config = Config::default();

        assert!(config.should_inspect_file(Path::new("app/models/user.rb")));
        assert!(config.should_inspect_file(Path::new("Gemfile")));
        assert!(config.should_inspect_file(Path::new("ruby_fast_cop.gemspec")));
        assert!(config.should_inspect_file(Path::new("config.ru")));
        assert!(!config.should_inspect_file(Path::new("README.md")));
    }

    #[test]
    fn test_default_all_cops_exclude_matches_rubocop_defaults() {
        let config = Config::default();

        assert!(config.is_excluded(Path::new("vendor/bundle/foo.rb")));
        assert!(config.is_excluded(Path::new("tmp/cache/foo.rb")));
        assert!(config.is_excluded(Path::new("node_modules/pkg/foo.rb")));
        assert!(config.is_excluded(Path::new(".git/hooks/pre-commit.rb")));
        assert!(!config.is_excluded(Path::new("app/models/user.rb")));
    }

    #[test]
    fn test_configless_project_under_tmp_is_not_excluded_by_tmp_pattern() {
        let project = std::env::temp_dir().join(format!(
            "ruby_fast_cop_configless_scope_{}",
            std::process::id()
        ));
        let config = Config::load(&project).unwrap();
        let source = project.join("lib/example.rb");

        assert!(!config.is_excluded(&source));
        assert!(config.should_inspect_file(&source));
    }

    #[test]
    fn test_configured_all_cops_include_overrides_default_include() {
        let yaml = r#"
AllCops:
  Include:
    - '**/*.rake'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert!(config.should_inspect_file(Path::new("tasks/build.rake")));
        assert!(!config.should_inspect_file(Path::new("app/models/user.rb")));
    }

    #[test]
    fn test_plugins_and_require_are_loader_keys_not_cops() {
        let yaml = r#"
plugins:
  - rubocop-rspec
require:
  - rubocop-performance
  - rubocop-rails

Style/StringLiterals:
  Enabled: false
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert!(!config.cops.contains_key("plugins"));
        assert!(!config.cops.contains_key("require"));
        assert!(config.cops.contains_key("Style/StringLiterals"));
        assert_eq!(
            config.all_cops.active_support_extensions_enabled,
            Some(true)
        );
    }

    #[test]
    fn test_extension_gem_name_normalizes_loader_entrypoints() {
        assert_eq!(
            extension_gem_name("rubocop/rails").as_deref(),
            Some("rubocop-rails")
        );
        assert_eq!(
            extension_gem_name("rubocop_rspec_rails").as_deref(),
            Some("rubocop-rspec-rails")
        );
        assert_eq!(
            extension_gem_name("rubocop-performance").as_deref(),
            Some("rubocop-performance")
        );
        assert_eq!(extension_gem_name("../lib/custom_cop"), None);
        assert_eq!(extension_gem_name("rubocop/cop/custom.rb"), None);
    }

    #[test]
    fn test_disabled_by_default_requires_explicit_enable() {
        let yaml = r#"
AllCops:
  DisabledByDefault: true

Style/StringLiterals:
  Enabled: true
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert!(config.is_cop_enabled("Style/StringLiterals"));
        assert!(!config.is_cop_enabled("Style/HashSyntax"));
    }

    #[test]
    fn test_disabled_by_default_ignores_bundled_default_enabled() {
        let mut config = Config::default();
        config.all_cops.disabled_by_default = Some(true);
        config.cops.insert(
            "Style/StringLiterals".to_string(),
            CopConfig {
                enabled: Some(true),
                enabled_configured: false,
                ..CopConfig::default()
            },
        );

        assert!(!config.is_cop_enabled("Style/StringLiterals"));

        config.cops.insert(
            "Style/StringLiterals".to_string(),
            CopConfig {
                enabled: Some(true),
                enabled_configured: true,
                ..CopConfig::default()
            },
        );

        assert!(config.is_cop_enabled("Style/StringLiterals"));
    }

    #[test]
    fn test_bundled_default_pending_uses_new_cops_setting() {
        let mut config = Config::default();
        config.all_cops.new_cops = Some("disable".to_string());
        config.cops.insert(
            "Style/ArrayIntersect".to_string(),
            CopConfig {
                enabled_pending: true,
                enabled_configured: false,
                ..CopConfig::default()
            },
        );

        assert!(!config.is_cop_enabled("Style/ArrayIntersect"));

        config.all_cops.new_cops = Some("enable".to_string());

        assert!(config.is_cop_enabled("Style/ArrayIntersect"));
    }

    #[test]
    fn test_department_enabled_flag_applies_to_cops() {
        let yaml = r#"
Style:
  Enabled: false

Style/StringLiterals:
  Enabled: true
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert!(config.is_cop_enabled("Style/StringLiterals"));
        assert!(!config.is_cop_enabled("Style/HashSyntax"));
        assert!(config.is_cop_enabled("Layout/LineLength"));
    }

    #[test]
    fn test_cop_enabled() {
        let yaml = r#"
Style/HashSyntax:
  Enabled: false

Style/StringMethods:
  Enabled: true
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        assert!(!config.is_cop_enabled("Style/HashSyntax"));
        assert!(config.is_cop_enabled("Style/StringMethods"));
        assert!(config.is_cop_enabled("Style/NonExistent")); // Default is enabled
    }

    #[test]
    fn test_pattern_matching() {
        let config = Config::default();

        // Basic patterns
        assert!(config.matches_pattern("vendor/bundle/foo.rb", "vendor/**/*"));
        assert!(config.matches_pattern("db/schema.rb", "db/schema.rb"));
        assert!(config.matches_pattern("spec/models/user_spec.rb", "spec/**/*"));
    }

    #[test]
    fn test_pattern_matching_brace_expansion() {
        let config = Config::default();

        // Brace expansion {a,b} - matches either a or b
        assert!(config.matches_pattern("spec/models/user_spec.rb", "{spec,test}/**/*"));
        assert!(config.matches_pattern("test/models/user_test.rb", "{spec,test}/**/*"));
        assert!(!config.matches_pattern("app/models/user.rb", "{spec,test}/**/*"));

        // Multiple options in braces
        assert!(config.matches_pattern("spec/foo.rb", "{spec,test,features}/**/*"));
        assert!(config.matches_pattern("test/foo.rb", "{spec,test,features}/**/*"));
        assert!(config.matches_pattern("features/foo.rb", "{spec,test,features}/**/*"));
    }

    #[test]
    fn test_pattern_matching_recursive() {
        let config = Config::default();

        // ** matches any depth
        assert!(config.matches_pattern("a/b/c/d/e.rb", "**/*.rb"));
        assert!(config.matches_pattern("foo.rb", "**/*.rb"));
        assert!(config.matches_pattern("spec/models/concerns/foo_spec.rb", "spec/**/*_spec.rb"));
    }

    #[test]
    fn test_pattern_matching_character_class() {
        let config = Config::default();

        // [abc] character class
        assert!(config.matches_pattern("test.rb", "tes[t].rb"));
        assert!(config.matches_pattern("file1.rb", "file[0-9].rb"));
        assert!(!config.matches_pattern("filea.rb", "file[0-9].rb"));
    }

    #[test]
    fn test_pattern_matching_single_wildcard() {
        let config = Config::default();

        // ? matches single character
        assert!(config.matches_pattern("file1.rb", "file?.rb"));
        assert!(config.matches_pattern("filea.rb", "file?.rb"));
        assert!(!config.matches_pattern("file12.rb", "file?.rb"));
    }

    #[test]
    fn test_is_excluded_for_cop() {
        let yaml = r#"
AllCops:
  Exclude:
    - 'vendor/**/*'

Metrics/BlockLength:
  Max: 50
  Exclude:
    - 'spec/**/*_spec.rb'
    - '{db,config}/**/*'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();

        // Global excludes
        assert!(config.is_excluded(Path::new("vendor/bundle/foo.rb")));
        assert!(!config.is_excluded(Path::new("app/models/user.rb")));

        // Cop-specific excludes
        assert!(
            config
                .is_excluded_for_cop(Path::new("spec/models/user_spec.rb"), "Metrics/BlockLength")
        );
        assert!(config.is_excluded_for_cop(
            Path::new("db/migrate/001_create_users.rb"),
            "Metrics/BlockLength"
        ));
        assert!(config.is_excluded_for_cop(Path::new("config/routes.rb"), "Metrics/BlockLength"));
        assert!(
            !config.is_excluded_for_cop(Path::new("app/models/user.rb"), "Metrics/BlockLength")
        );

        // Global exclude applies to all cops
        assert!(
            config.is_excluded_for_cop(Path::new("vendor/bundle/foo.rb"), "Metrics/BlockLength")
        );
    }

    #[test]
    fn test_exclude_with_absolute_paths() {
        let yaml = r#"
AllCops:
  Exclude:
    - 'vendor/**/*'

Metrics/BlockLength:
  Exclude:
    - 'spec/**/*_spec.rb'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new("/project")).unwrap();

        // Absolute paths match relative patterns through the config base, not
        // through an arbitrary same-named ancestor such as the OS /tmp folder.
        assert!(config.is_excluded(Path::new("/project/vendor/bundle/foo.rb")));
        assert!(config.is_excluded_for_cop(
            Path::new("/project/spec/models/user_spec.rb"),
            "Metrics/BlockLength"
        ));
        assert!(!config.is_excluded(Path::new("/tmp/project/vendor/bundle/foo.rb")));
    }

    #[cfg(unix)]
    #[test]
    fn test_exclude_matches_canonical_absolute_paths() {
        let root = std::env::temp_dir().join(format!(
            "ruby_fast_cop_config_symlink_{}",
            std::process::id()
        ));
        let real_root = root.join("real");
        let link_root = root.join("link");
        let file_path = real_root.join("app/models/user.rb");
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, "").unwrap();
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        let canonical_file_path = std::fs::canonicalize(&file_path).unwrap();
        let yaml = format!(
            "AllCops:\n  Exclude:\n    - '{}'\n",
            canonical_file_path.to_string_lossy()
        );
        let config = Config::parse_with_inheritance(&yaml, Path::new(".")).unwrap();

        assert!(config.is_excluded(&link_root.join("app/models/user.rb")));

        let relative_yaml = "AllCops:\n  Exclude:\n    - '**/tmp/**/*'\n";
        let relative_config =
            Config::parse_with_inheritance(relative_yaml, Path::new(".")).unwrap();
        assert!(!relative_config.is_excluded(&link_root.join("app/models/user.rb")));

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_exclude_brace_expansion_with_absolute_paths() {
        let yaml = r#"
Metrics/BlockLength:
  Exclude:
    - '{spec,test}/**/*'
    - '{db,config}/**/*'
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new("/my/project")).unwrap();

        // Brace expansion with absolute paths
        assert!(config.is_excluded_for_cop(
            Path::new("/my/project/spec/models/user_spec.rb"),
            "Metrics/BlockLength"
        ));
        assert!(config.is_excluded_for_cop(
            Path::new("/my/project/test/models/user_test.rb"),
            "Metrics/BlockLength"
        ));
        assert!(config.is_excluded_for_cop(
            Path::new("/my/project/db/migrate/001_create.rb"),
            "Metrics/BlockLength"
        ));
        assert!(config.is_excluded_for_cop(
            Path::new("/my/project/config/routes.rb"),
            "Metrics/BlockLength"
        ));

        // Should NOT match app directory
        assert!(!config.is_excluded_for_cop(
            Path::new("/my/project/app/models/user.rb"),
            "Metrics/BlockLength"
        ));
    }

    #[test]
    fn test_inherit_from() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        // Create parent config
        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Layout/LineLength:
  Max: 80
Style/HashSyntax:
  EnforcedStyle: hash_rockets
"#,
        )
        .unwrap();

        // Create child config
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml

Style/HashSyntax:
  EnforcedStyle: ruby19

Layout/LineLength:
  Exclude:
    - 'spec/**/*'
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();

        // Child's HashSyntax should override parent
        let hash_syntax = config.cops.get("Style/HashSyntax").unwrap();
        assert_eq!(hash_syntax.enforced_style, Some("ruby19".to_string()));

        // Parent's LineLength Max should be inherited
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(80));
        assert!(line_length.exclude.contains(&"spec/**/*".to_string()));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherit_from_exclude_overrides_by_default() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_override");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Metrics/BlockLength:
  Exclude:
    - 'spec/**/*'
"#,
        )
        .unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml

Metrics/BlockLength:
  Exclude:
    - 'test/**/*'
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(block_length.exclude, vec!["test/**/*"]);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherit_mode_merge_exclude() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_merge");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Metrics/BlockLength:
  Exclude:
    - 'spec/**/*'
"#,
        )
        .unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml
inherit_mode:
  merge:
    - Exclude

Metrics/BlockLength:
  Exclude:
    - 'test/**/*'
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(
            block_length.exclude,
            vec!["**/*.gemspec", "spec/**/*", "test/**/*"]
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherit_mode_merges_custom_array_settings() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_custom_array_merge");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Layout/LineLength:
  AllowedPatterns:
    - '\s#\srubocop'
"#,
        )
        .unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml
inherit_mode:
  merge:
    - AllowedPatterns

Layout/LineLength:
  AllowedPatterns:
    - '^RSpec\.describe'
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let patterns = config
            .get_cop_config("Layout/LineLength")
            .unwrap()
            .raw
            .get("AllowedPatterns")
            .unwrap()
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(serde_yaml::Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(patterns, vec![r"\s#\srubocop", r"^RSpec\.describe"]);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherit_mode_unions_multiple_bases_scalars_and_nested_maps() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_array_scalar_map_matrix");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("first.yml"),
            r#"
Layout/LineLength:
  AllowedPatterns:
    - first
    - shared
  AllowedMethods: first_method
  NestedOptions:
    First: first
    Shared: first
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join("second.yml"),
            r#"
Layout/LineLength:
  inherit_mode:
    merge:
      - AllowedPatterns
  AllowedPatterns:
    - shared
    - second
  AllowedMethods:
    - second_method
  NestedOptions:
    Second: second
    Shared: second
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from:
  - first.yml
  - second.yml
inherit_mode:
  merge:
    - AllowedPatterns
    - AllowedMethods

Layout/LineLength:
  inherit_mode:
    merge:
      - AllowedPatterns
      - AllowedMethods
  AllowedPatterns:
    - shared
    - local
  AllowedMethods:
    - local_method
  NestedOptions:
    Local: local
    Shared: local
"#,
        )
        .unwrap();

        let config =
            Config::load_from_file_without_bundled_default(&temp_dir.join(".rubocop.yml")).unwrap();
        let raw = &config.cops["Layout/LineLength"].raw;
        let strings = |key: &str| {
            raw[key]
                .as_sequence()
                .unwrap()
                .iter()
                .filter_map(serde_yaml::Value::as_str)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            strings("AllowedPatterns"),
            vec!["first", "shared", "second", "local"]
        );
        assert_eq!(
            strings("AllowedMethods"),
            vec!["first_method", "second_method", "local_method"]
        );
        let nested = raw["NestedOptions"].as_mapping().unwrap();
        assert_eq!(nested["First"].as_str(), Some("first"));
        assert_eq!(nested["Second"].as_str(), Some("second"));
        assert_eq!(nested["Local"].as_str(), Some("local"));
        assert_eq!(nested["Shared"].as_str(), Some("local"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_per_cop_override_wins_root_merge_per_setting() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_override_precedence");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Layout/LineLength:
  AllowedPatterns:
    - parent
  AllowedMethods:
    - parent_method
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml
inherit_mode:
  merge:
    - AllowedPatterns
    - AllowedMethods

Layout/LineLength:
  inherit_mode:
    override:
      - AllowedPatterns
    merge:
      - AllowedMethods
  AllowedPatterns:
    - local
  AllowedMethods:
    - local_method
"#,
        )
        .unwrap();

        let config =
            Config::load_from_file_without_bundled_default(&temp_dir.join(".rubocop.yml")).unwrap();
        let raw = &config.cops["Layout/LineLength"].raw;
        assert_eq!(
            raw["AllowedPatterns"],
            serde_yaml::from_str::<serde_yaml::Value>("[local]").unwrap()
        );
        assert_eq!(
            raw["AllowedMethods"],
            serde_yaml::from_str::<serde_yaml::Value>("[parent_method, local_method]").unwrap()
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_section_inherit_mode_shadows_root_mode() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_section_mode_shadows_root");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
AllCops:
  Include:
    - parent.rb
  Exclude:
    - parent.generated.rb
Layout/LineLength:
  AllowedPatterns:
    - parent
  AllowedMethods:
    - parent_method
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml
inherit_mode:
  merge:
    - Include
    - Exclude
    - AllowedPatterns
    - AllowedMethods
AllCops:
  inherit_mode:
    merge:
      - Exclude
  Include:
    - local.rb
  Exclude:
    - local.generated.rb
Layout/LineLength:
  inherit_mode:
    merge:
      - AllowedMethods
  AllowedPatterns:
    - local
  AllowedMethods:
    - local_method
"#,
        )
        .unwrap();

        let config =
            Config::load_from_file_without_bundled_default(&temp_dir.join(".rubocop.yml")).unwrap();
        assert_eq!(config.all_cops.include, vec!["local.rb"]);
        assert_eq!(
            config.all_cops.exclude,
            vec!["parent.generated.rb", "local.generated.rb"]
        );
        let raw = &config.cops["Layout/LineLength"].raw;
        assert_eq!(
            raw["AllowedPatterns"],
            serde_yaml::from_str::<serde_yaml::Value>("[local]").unwrap()
        );
        assert_eq!(
            raw["AllowedMethods"],
            serde_yaml::from_str::<serde_yaml::Value>("[parent_method, local_method]").unwrap()
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherited_root_modes_apply_in_rubocop_reverse_base_order() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_root_mode_order");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("first.yml"),
            r#"
inherit_mode:
  merge:
    - AllowedPatterns
Layout/LineLength:
  AllowedPatterns:
    - first
  AllowedMethods:
    - first_method
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join("second.yml"),
            r#"
inherit_mode:
  override:
    - AllowedMethods
Layout/LineLength:
  AllowedPatterns:
    - second
  AllowedMethods:
    - second_method
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from:
  - first.yml
  - second.yml
Layout/LineLength:
  AllowedPatterns:
    - local
  AllowedMethods:
    - local_method
"#,
        )
        .unwrap();

        let config =
            Config::load_from_file_without_bundled_default(&temp_dir.join(".rubocop.yml")).unwrap();
        let raw = &config.cops["Layout/LineLength"].raw;
        assert_eq!(
            raw["AllowedPatterns"],
            serde_yaml::from_str::<serde_yaml::Value>("[first, local]").unwrap()
        );
        assert_eq!(
            raw["AllowedMethods"],
            serde_yaml::from_str::<serde_yaml::Value>("[local_method]").unwrap()
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherited_root_mode_obeys_yaml_mapping_order() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_root_mode_mapping_order");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join("parent.yml"),
            r#"
Layout/LineLength:
  AllowedPatterns:
    - parent
inherit_mode:
  merge:
    - AllowedPatterns
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: parent.yml
Layout/LineLength:
  AllowedPatterns:
    - local
"#,
        )
        .unwrap();

        let config =
            Config::load_from_file_without_bundled_default(&temp_dir.join(".rubocop.yml")).unwrap();
        assert_eq!(
            config.cops["Layout/LineLength"].raw["AllowedPatterns"],
            serde_yaml::from_str::<serde_yaml::Value>("[local]").unwrap()
        );
        assert_eq!(
            config
                .inherit_mode
                .as_ref()
                .and_then(|mode| mode.merge.as_ref()),
            Some(&vec!["AllowedPatterns".to_string()])
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_explicit_empty_all_cops_arrays_override_defaults() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_empty_all_cops_arrays");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_mode:
  merge:
    - Include
    - Exclude
    - RubyInterpreters
AllCops:
  inherit_mode:
    override:
      - Include
      - Exclude
      - RubyInterpreters
  Include: []
  Exclude: []
  RubyInterpreters: []
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        assert!(config.all_cops.include.is_empty());
        assert!(config.all_cops.exclude.is_empty());
        assert!(config.all_cops.ruby_interpreters.is_empty());
        assert_eq!(config.effective_all_cops_include().count(), 0);
        assert_eq!(config.effective_all_cops_exclude().count(), 0);
        assert_eq!(config.effective_ruby_interpreters().count(), 0);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_cop_setting_provenance_distinguishes_bundled_defaults() {
        let yaml = r#"
Lint/RedundantSafeNavigation:
  AllowedMethods:
    - custom_nil_safe?
"#;
        let mut config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        assert!(config.is_cop_setting_configured("Lint/RedundantSafeNavigation", "AllowedMethods"));

        config
            .cops
            .get_mut("Lint/RedundantSafeNavigation")
            .unwrap()
            .configured_keys
            .clear();
        assert!(
            !config.is_cop_setting_configured("Lint/RedundantSafeNavigation", "AllowedMethods")
        );
    }

    #[test]
    fn test_inherit_from_is_file_only() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_file_inherit");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        // Create a shared config file
        fs::write(
            temp_dir.join("shared.yml"),
            r#"
Layout/LineLength:
  Max: 100
"#,
        )
        .unwrap();

        // Create project config that inherits from file
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: shared.yml

Metrics/BlockLength:
  Max: 30
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();

        // Should have inherited from file
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(100));

        // Should have local config too
        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(block_length.max, Some(30));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherit_from_glob_loads_matching_configs_in_order() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_glob");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("config")).unwrap();

        fs::write(
            temp_dir.join("config/a.yml"),
            r#"
Layout/LineLength:
  Max: 90
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join("config/b.yml"),
            r#"
Layout/LineLength:
  Max: 100
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: config/*.yml
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(100));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_inherited_dot_rubocop_include_paths_are_relative_to_derived_config() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_inherit_include_paths");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("sub")).unwrap();

        fs::write(
            temp_dir.join("sub/.rubocop_base.yml"),
            r#"
AllCops:
  Include:
    - custom/**/*.rb

Metrics/BlockLength:
  Include:
    - specs/**/*.rb
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: sub/.rubocop_base.yml
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        assert_eq!(config.all_cops.include, vec!["sub/custom/**/*.rb"]);
        assert!(config.should_inspect_file(&temp_dir.join("sub/custom/file.rb")));
        assert!(!config.should_inspect_file(&temp_dir.join("custom/file.rb")));

        let block_length = config.cops.get("Metrics/BlockLength").unwrap();
        assert_eq!(block_length.include, vec!["sub/specs/**/*.rb"]);
        assert!(config.is_included_for_cop(
            &temp_dir.join("sub/specs/block_length.rb"),
            "Metrics/BlockLength"
        ));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_remote_inherit_from_resolves_relative_paths_like_rubocop() {
        assert_eq!(
            resolve_remote_inherit_from("https://example.com/config/base.yml", "shared.yml"),
            "https://example.com/config/shared.yml"
        );
        assert_eq!(
            resolve_remote_inherit_from("https://example.com/config/base.yml", "./shared.yml"),
            "https://example.com/config/shared.yml"
        );
        assert_eq!(
            resolve_remote_inherit_from("https://example.com/config/base.yml", "/shared.yml"),
            "https://example.com/shared.yml"
        );
        assert_eq!(
            resolve_remote_inherit_from(
                "https://example.com/config/base.yml",
                "https://other.example/style.yml"
            ),
            "https://other.example/style.yml"
        );
    }

    #[test]
    fn test_remote_inherit_from_loads_http_config() {
        let Ok(output) = std::process::Command::new("ruby")
            .arg("-rwebrick")
            .arg("-e")
            .arg("exit")
            .output()
        else {
            return;
        };
        if !output.status.success() {
            return;
        }

        use std::fs;
        use std::process::{Command, Stdio};
        use std::thread;
        use std::time::Duration;

        let temp_dir = std::env::temp_dir().join("rubocop_test_remote_inherit");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("remote")).unwrap();

        fs::write(
            temp_dir.join("remote/base.yml"),
            r#"
inherit_from: shared.yml

Layout/LineLength:
  Max: 90
"#,
        )
        .unwrap();
        fs::write(
            temp_dir.join("remote/shared.yml"),
            r#"
Style/StringLiterals:
  Enabled: false

Layout/LineLength:
  Max: 100
"#,
        )
        .unwrap();

        let port_file = temp_dir.join("port");
        let mut server = match Command::new("ruby")
            .arg("-rwebrick")
            .arg("-e")
            .arg(
                r#"
root = ARGV.fetch(0)
port_file = ARGV.fetch(1)
server = WEBrick::HTTPServer.new(
  Port: 0,
  BindAddress: '127.0.0.1',
  DocumentRoot: root,
  Logger: WEBrick::Log.new(File::NULL),
  AccessLog: []
)
File.write(port_file, server.config[:Port])
trap('TERM') { server.shutdown }
server.start
"#,
            )
            .arg(temp_dir.join("remote"))
            .arg(&port_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                let _ = fs::remove_dir_all(&temp_dir);
                return;
            }
        };

        let port = (0..50)
            .find_map(|_| {
                let value = fs::read_to_string(&port_file).ok();
                if value.is_none() {
                    thread::sleep(Duration::from_millis(50));
                }
                value
            })
            .and_then(|value| value.trim().parse::<u16>().ok());

        let Some(port) = port else {
            let _ = server.kill();
            let _ = server.wait();
            let _ = fs::remove_dir_all(&temp_dir);
            return;
        };

        let cache_root = temp_dir.join("cache-root");
        fs::write(
            temp_dir.join(".rubocop.yml"),
            format!(
                "AllCops:\n  CacheRootDirectory: {}\n\
                 inherit_from: http://127.0.0.1:{port}/base.yml\n",
                cache_root.display()
            ),
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        assert!(!config.is_cop_enabled("Style/StringLiterals"));
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(90));
        assert_eq!(
            fs::read_dir(cache_root.join("rubocop_cache"))
                .unwrap()
                .count(),
            2,
            "top-level CacheRootDirectory must own direct and nested remote configs"
        );

        let _ = server.kill();
        let _ = server.wait();
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_remote_cache_fallback_matches_rubocop_failure_boundary() {
        use std::fs;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        fn server(response: &'static str) -> (String, thread::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let handle = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 4096];
                let size = stream.read(&mut request).unwrap();
                stream.write_all(response.as_bytes()).unwrap();
                String::from_utf8_lossy(&request[..size]).into_owned()
            });
            (format!("http://{address}/config.yml"), handle)
        }

        let temp_dir = std::env::temp_dir().join(format!(
            "ruby_fast_cop_remote_failure_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let cache = temp_dir.join("cached.yml");
        fs::write(&cache, "Layout/LineLength:\n  Max: 90\n").unwrap();

        let (not_modified_url, not_modified_server) =
            server("HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        download_remote_config_to(&not_modified_url, &cache).unwrap();
        let request = not_modified_server.join().unwrap();
        assert!(request.contains("If-Modified-Since:"));
        assert_eq!(
            fs::read_to_string(&cache).unwrap(),
            "Layout/LineLength:\n  Max: 90\n"
        );

        let (http_error_url, http_error_server) = server(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let error = download_remote_config_to(&http_error_url, &cache)
            .unwrap_err()
            .to_string();
        http_error_server.join().unwrap();
        assert!(error.contains("500"), "{error}");
        assert_eq!(
            fs::read_to_string(&cache).unwrap(),
            "Layout/LineLength:\n  Max: 90\n"
        );

        let unavailable = TcpListener::bind("127.0.0.1:0").unwrap();
        let unavailable_url = format!("http://{}/config.yml", unavailable.local_addr().unwrap());
        drop(unavailable);
        let error = download_remote_config_to(&unavailable_url, &cache)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Connection refused"), "{error}");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_remote_errors_redact_basic_auth_credentials() {
        let url = "https://user:secret@example.com/config.yml";
        assert_eq!(
            redact_remote_url(url),
            "https://example.com/config.yml".to_string()
        );
        assert_eq!(
            redact_remote_message(url, "failed for user:secret@example.com"),
            "failed for [REDACTED]@example.com".to_string()
        );
    }

    #[test]
    fn test_remote_cache_filename_matches_rubocop() {
        let root = Path::new("/cache");
        assert_eq!(
            remote_cache_path("https://example.com/path/My.Config.YAML?token=1", root),
            root.join("My.Config-e8692e246f0f99a1ac91be69bc989a47.yml")
        );
    }

    #[derive(Default, serde::Deserialize, Debug, PartialEq)]
    #[serde(default, rename_all = "PascalCase")]
    struct TypedCfg {
        enforced_style: String,
        max: usize,
    }

    #[derive(Default, serde::Deserialize, Debug, PartialEq)]
    #[serde(default, rename_all = "PascalCase")]
    struct DebuggerCfg {
        debugger_methods: Vec<String>,
    }

    #[test]
    fn test_typed_happy_path() {
        let yaml = r#"
Style/Foo:
  EnforcedStyle: exploded
  Max: 42
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        let cfg: TypedCfg = config.typed("Style/Foo");
        assert_eq!(
            cfg,
            TypedCfg {
                enforced_style: "exploded".to_string(),
                max: 42,
            }
        );
    }

    #[test]
    fn test_typed_missing_cop_returns_default() {
        let config = Config::default();
        let cfg: TypedCfg = config.typed("Nonexistent/Cop");
        assert_eq!(cfg, TypedCfg::default());
    }

    #[test]
    fn test_typed_partial_keys_fall_back_to_field_defaults() {
        let yaml = r#"
Style/Foo:
  Max: 7
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        let cfg: TypedCfg = config.typed("Style/Foo");
        assert_eq!(cfg.max, 7);
        assert_eq!(cfg.enforced_style, String::default());
    }

    #[test]
    fn test_typed_type_mismatch_falls_back_silently() {
        let yaml = r#"
Style/Foo:
  Max: "not a number"
  EnforcedStyle: exploded
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        // Deserialization of the whole struct fails → full default.
        let cfg: TypedCfg = config.typed("Style/Foo");
        assert_eq!(cfg, TypedCfg::default());
    }

    #[test]
    fn test_typed_vec_field() {
        let yaml = r#"
Lint/Debugger:
  DebuggerMethods:
    - pry
    - byebug
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        let cfg: DebuggerCfg = config.typed("Lint/Debugger");
        assert_eq!(
            cfg.debugger_methods,
            vec!["pry".to_string(), "byebug".to_string()]
        );
    }

    #[test]
    fn test_renamed_cop_config_is_canonicalized() {
        let yaml = r#"
Naming/PredicateName:
  ForbiddenPrefixes:
    - is_
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        assert!(config.get_cop_config("Naming/PredicateName").is_some());
        assert!(config.get_cop_config("Naming/PredicatePrefix").is_some());
        assert!(config.cops.contains_key("Naming/PredicatePrefix"));
        assert!(!config.cops.contains_key("Naming/PredicateName"));
    }

    #[test]
    fn test_yaml_anchors_merge_keys_and_ruby_tags_match_psych_values() {
        let yaml = r#"
shared: &shared
  Enabled: true
  Max: 80

Layout/LineLength:
  <<: *shared
  Max: 100
  AllowedPatterns:
    - !ruby/regexp /^generated_/i
  AllowedMethods:
    - !ruby/symbol generated
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.enabled, Some(true));
        assert_eq!(line_length.max, Some(100));
        assert_eq!(
            line_length.raw["AllowedPatterns"].as_sequence().unwrap()[0].as_str(),
            Some("(?i:^generated_)")
        );
        assert_eq!(
            line_length.raw["AllowedMethods"].as_sequence().unwrap()[0].as_str(),
            Some("generated")
        );
    }

    #[test]
    fn test_yaml_rejects_unpermitted_ruby_classes() {
        let error = Config::parse_with_inheritance(
            "Layout/LineLength:\n  Max: !ruby/object:Object {}\n",
            Path::new("."),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("Tried to load unspecified class: Object"),
            "{error}"
        );
    }

    #[test]
    fn test_yaml_validates_stream_but_uses_first_document() {
        let config = Config::parse_with_inheritance(
            "---\nLayout/LineLength:\n  Max: 90\n---\nLayout/LineLength:\n  Max: 10\n",
            Path::new("."),
        )
        .unwrap();
        assert_eq!(config.cops.get("Layout/LineLength").unwrap().max, Some(90));

        let empty = Config::parse_with_inheritance("", Path::new(".")).unwrap();
        assert!(empty.cops.is_empty());
        let null = Config::parse_with_inheritance("~\n", Path::new(".")).unwrap();
        assert!(null.cops.is_empty());

        let non_mapping = Config::parse_with_inheritance("false\n", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(
            non_mapping.contains("Malformed configuration in (configuration)"),
            "{non_mapping}"
        );

        let error = Config::parse_with_inheritance(
            "---\nLayout/LineLength:\n  Max: 90\n---\nAllCops: [\n",
            Path::new("."),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("Failed to parse config"), "{error}");
    }

    #[test]
    fn test_yaml_uses_psych_boolean_scalar_semantics() {
        let yaml = r#"
Naming/MethodParameterName:
  AllowedNames:
    - on
    - off
    - yes
    - no
    - true
    - false
  Nested:
    on: yes
  Flow: [on, off, {yes: no}, http://example.test/#on]
  Quoted: ["on", 'off']
  FragmentThenScalar: [http://example.test/#fragment, on]
  Comment: on # off stays comment text
  Description: |
    on
    off
"#;
        let config = Config::parse_with_inheritance(yaml, Path::new(".")).unwrap();
        let raw = &config.cops["Naming/MethodParameterName"].raw;
        assert_eq!(
            raw["AllowedNames"],
            serde_yaml::from_str::<serde_yaml::Value>("['on', 'off', 'yes', 'no', true, false]")
                .unwrap()
        );
        assert_eq!(raw["Nested"]["on"].as_str(), Some("yes"));
        assert_eq!(raw["Flow"][0].as_str(), Some("on"));
        assert_eq!(raw["Flow"][1].as_str(), Some("off"));
        assert_eq!(raw["Flow"][2]["yes"].as_str(), Some("no"));
        assert_eq!(raw["Flow"][3].as_str(), Some("http://example.test/#on"));
        assert_eq!(raw["Quoted"][0].as_str(), Some("on"));
        assert_eq!(raw["Quoted"][1].as_str(), Some("off"));
        assert_eq!(
            raw["FragmentThenScalar"][0].as_str(),
            Some("http://example.test/#fragment")
        );
        assert_eq!(raw["FragmentThenScalar"][1].as_str(), Some("on"));
        assert_eq!(raw["Comment"].as_str(), Some("on"));
        assert_eq!(raw["Description"].as_str(), Some("on\noff\n"));
    }

    #[test]
    fn test_inherit_from_nonexistent_literal_is_an_error() {
        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_missing_file");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        // Create project config that inherits from non-existent file
        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
inherit_from: nonexistent.yml

Metrics/BlockLength:
  Max: 30
"#,
        )
        .unwrap();

        let error = Config::load(&temp_dir).unwrap_err().to_string();
        assert!(error.contains("nonexistent.yml"), "{error}");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_load_from_file_evaluates_erb_like_rubocop() {
        if std::process::Command::new("ruby")
            .arg("-v")
            .output()
            .is_err()
        {
            return;
        }

        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_config_erb");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"<% expected_dir = "rubocop_test_config_erb" %>
Layout/LineLength:
  Max: <%= File.basename(Dir.pwd) == expected_dir && ENV.key?("PATH") ? 42 : 41 %>
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(42));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_erb_sees_loaded_rubocop_like_inherited_gem_configs() {
        let mut probe = std::process::Command::new("ruby");
        if std::env::var_os("BUNDLE_GEMFILE").is_some() {
            probe.arg("-rbundler/setup");
        }
        let rubocop_available = probe
            .arg("-e")
            .arg("require 'rubocop'")
            .output()
            .is_ok_and(|output| output.status.success());
        if !rubocop_available {
            return;
        }

        use std::fs;
        let temp_dir = std::env::temp_dir().join("rubocop_test_config_erb_loaded_spec");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        fs::write(
            temp_dir.join(".rubocop.yml"),
            r#"
Layout/LineLength:
  Max: <%= Gem.loaded_specs.fetch("rubocop").name == "rubocop" ? 42 : 41 %>
"#,
        )
        .unwrap();

        let config = Config::load(&temp_dir).unwrap();
        let line_length = config.cops.get("Layout/LineLength").unwrap();
        assert_eq!(line_length.max, Some(42));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
