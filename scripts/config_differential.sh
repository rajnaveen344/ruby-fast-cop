#!/usr/bin/env bash
set -euo pipefail

# Compare parsed effective `--show-cops` output for every implemented cop.
#
# Usage:
#   scripts/config_differential.sh [PROJECT_DIR] [CONFIG]
#
# Optional environment:
#   BUNDLE_GEMFILE  RuboCop bundle shared by both tools
#   OUT_DIR         Artifact directory (default: /tmp/ruby-fast-cop-config-differential)

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROJECT_DIR="${1:-$REPO_ROOT}"
CONFIG="${2:-}"
OUT_DIR="${OUT_DIR:-/tmp/ruby-fast-cop-config-differential}"
FASTCOP="$REPO_ROOT/target/release/ruby-fast-cop"
RUBOCOP=(rubocop)
if [[ -n "${BUNDLE_GEMFILE:-}" || -f "$PROJECT_DIR/Gemfile" ]]; then
  RUBOCOP=(bundle exec rubocop)
fi

mkdir -p "$OUT_DIR"

echo ">> Building ruby-fast-cop (release)"
(cd "$REPO_ROOT" && RUSTFLAGS="${RUSTFLAGS:--Awarnings}" cargo build --release --bin ruby-fast-cop --quiet)

FAST_ARGS=(--no-warnings --show-cops)
RUBOCOP_ARGS=(--show-cops)
if [[ -n "$CONFIG" ]]; then
  FAST_ARGS+=("--config=$CONFIG")
  RUBOCOP_ARGS+=("--config=$CONFIG")
fi

echo ">> Capturing effective config from RuboCop"
(
  cd "$PROJECT_DIR"
  "${RUBOCOP[@]}" "${RUBOCOP_ARGS[@]}"
) > "$OUT_DIR/rubocop.yml"

echo ">> Capturing effective config from ruby-fast-cop"
(
  cd "$PROJECT_DIR"
  "$FASTCOP" "${FAST_ARGS[@]}"
) > "$OUT_DIR/ruby-fast-cop.yml"

"$FASTCOP" --list-cops > "$OUT_DIR/supported-cops.txt"

ruby -ryaml -rjson - "$OUT_DIR" <<'RUBY'
out_dir = ARGV.fetch(0)

normalize = lambda do |value|
  case value
  when Regexp
    flags = +''
    flags << 'i' unless (value.options & Regexp::IGNORECASE).zero?
    flags << 's' unless (value.options & Regexp::MULTILINE).zero?
    flags << 'x' unless (value.options & Regexp::EXTENDED).zero?
    flags.empty? ? value.source : "(?#{flags}:#{value.source})"
  when Symbol
    value.to_s
  when Hash
    value.to_h { |key, child| [key.to_s, normalize.call(child)] }
  when Array
    value.map { |child| normalize.call(child) }
  else
    value
  end
end

load_yaml = lambda do |name|
  path = File.join(out_dir, name)
  value = YAML.safe_load_file(
    path,
    permitted_classes: [Regexp, Symbol],
    aliases: true
  )
  abort "error: #{path} did not contain a YAML mapping" unless value.is_a?(Hash)
  normalize.call(value)
end

fast = load_yaml.call('ruby-fast-cop.yml')
rubocop = load_yaml.call('rubocop.yml')
supported = File.readlines(File.join(out_dir, 'supported-cops.txt'), chomp: true)

missing_fast = supported.reject { |name| fast.key?(name) }
missing_rubocop = supported.reject { |name| rubocop.key?(name) }
differences = supported.each_with_object({}) do |name, result|
  next if fast[name] == rubocop[name]

  fast_config = fast[name] || {}
  rubocop_config = rubocop[name] || {}
  keys = (fast_config.keys | rubocop_config.keys).select do |key|
    fast_config[key] != rubocop_config[key]
  end
  result[name] = keys.to_h do |key|
    [key, { 'ruby-fast-cop' => fast_config[key], 'rubocop' => rubocop_config[key] }]
  end
end

summary = {
  'supported_cops' => supported.length,
  'missing_from_ruby_fast_cop' => missing_fast,
  'missing_from_rubocop' => missing_rubocop,
  'different_cops' => differences.length,
  'differences' => differences
}
File.write(File.join(out_dir, 'summary.json'), JSON.pretty_generate(summary) << "\n")

puts "supported cops: #{supported.length}"
puts "missing from ruby-fast-cop: #{missing_fast.length}"
puts "missing from rubocop: #{missing_rubocop.length}"
puts "different cops: #{differences.length}"

unless missing_fast.empty? && missing_rubocop.empty? && differences.empty?
  differences.first(30).each do |name, settings|
    warn "#{name}: #{settings.keys.join(', ')}"
  end
  abort "effective config differential failed; see #{out_dir}/summary.json"
end
RUBY

{
  echo "generated_at_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "project_dir: $(cd "$PROJECT_DIR" && pwd)"
  echo "config: ${CONFIG:-discovered/default}"
  echo "ruby_fast_cop_sha: $(git -C "$REPO_ROOT" rev-parse HEAD)"
  echo "ruby_fast_cop_version: $("$FASTCOP" --version)"
  echo "rubocop_version: $(cd "$PROJECT_DIR" && "${RUBOCOP[@]}" -V)"
  echo "bundle_gemfile: ${BUNDLE_GEMFILE:-default Bundler discovery}"
} > "$OUT_DIR/metadata.txt"

echo "Effective config exact. Artifacts: $OUT_DIR"
