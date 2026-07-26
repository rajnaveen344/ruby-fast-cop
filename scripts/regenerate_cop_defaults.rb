# frozen_string_literal: true

require "digest"
require "yaml"

PINNED_VERSION = "1.85.0"
PINNED_DEFAULT_SHA256 = "5db130815d99800b16b125dfc3b661faacf05a3b5d5c6fbbbe5ec776a79d9d7e"

repo_root = File.expand_path("..", __dir__)
output_path = File.join(repo_root, "src/cop_defaults.rs")
source_path = ENV["RUBOCOP_DEFAULT_YML"]
source_path ||= File.join(
  Gem::Specification.find_by_name("rubocop", "= #{PINNED_VERSION}").full_gem_path,
  "config/default.yml"
)

actual_sha256 = Digest::SHA256.file(source_path).hexdigest
unless actual_sha256 == PINNED_DEFAULT_SHA256
  abort <<~ERROR
    error: unexpected RuboCop default config digest
      source:   #{source_path}
      expected: #{PINNED_DEFAULT_SHA256}
      actual:   #{actual_sha256}
  ERROR
end

defaults = YAML.safe_load_file(
  source_path,
  permitted_classes: [Regexp, Symbol],
  aliases: true
)
cops = defaults.select do |name, config|
  name.include?("/") && config.is_a?(Hash)
end

categories = {
  "DISABLED_BY_DEFAULT" => cops.filter_map { |name, config| name if config["Enabled"] == false },
  "PENDING_BY_DEFAULT" => cops.filter_map { |name, config| name if config["Enabled"] == "pending" },
  "UNSAFE_AUTOCORRECT" => cops.filter_map do |name, config|
    name if config["SafeAutoCorrect"] == false
  end,
  "UNSAFE" => cops.filter_map { |name, config| name if config["Safe"] == false }
}.transform_values(&:sort)

lines = [
  "//! Auto-generated default-enablement and safety tables for RuboCop cops.",
  "//!",
  "//! Source: RuboCop #{PINNED_VERSION} `config/default.yml`.",
  "//! SHA-256: `#{PINNED_DEFAULT_SHA256}`.",
  "//! Cops without an explicit entry use RuboCop's enabled/safe defaults.",
  "//!",
  "//! Regenerate or verify with `scripts/regenerate_cop_defaults.sh [--check]`.",
  ""
]

descriptions = {
  "DISABLED_BY_DEFAULT" => [
    "/// Cops marked `Enabled: false` in RuboCop's default.yml."
  ],
  "PENDING_BY_DEFAULT" => [
    "/// Cops marked `Enabled: pending` in RuboCop's default.yml.",
    "/// These run only when `AllCops.NewCops: enable` is set."
  ],
  "UNSAFE_AUTOCORRECT" => [
    "/// Cops marked `SafeAutoCorrect: false` in RuboCop's default.yml.",
    "/// Their corrections run with `-A`, but not safe `-a`."
  ],
  "UNSAFE" => [
    "/// Cops marked `Safe: false` in RuboCop's default.yml.",
    "/// `--safe` excludes them and their corrections require `-A`."
  ]
}

categories.each do |constant, names|
  lines.concat(descriptions.fetch(constant))
  lines << "pub const #{constant}: &[&str] = &["
  names.each { |name| lines << %(    "#{name}",) }
  lines << "];"
  lines << ""
end

lines.pop
generated = "#{lines.join("\n")}\n"
if ARGV == ["--check"]
  current = File.read(output_path)
  abort "error: #{output_path} is stale; run scripts/regenerate_cop_defaults.sh" if current != generated

  puts "cop defaults are current (RuboCop #{PINNED_VERSION}, #{actual_sha256})"
elsif ARGV.empty?
  File.write(output_path, generated)
  puts "Wrote #{output_path}"
  categories.each { |name, values| puts "  #{name.downcase.tr("_", "-")}: #{values.length}" }
else
  abort "usage: scripts/regenerate_cop_defaults.sh [--check]"
end
