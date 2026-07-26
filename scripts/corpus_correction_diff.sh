#!/usr/bin/env bash
# Compare RuboCop and ruby-fast-cop corrected bytes on an isolated corpus copy.
#
# Usage:
#   scripts/corpus_correction_diff.sh CORPUS TARGET_RUBY PATHS BUNDLE_GEMFILE MODE
#
# MODE is "safe" (-a) or "all" (-A). PATHS is a comma-separated list relative
# to the corpus root. The source corpus must be a Git checkout; it is never
# modified.

set -euo pipefail

if [[ $# -ne 5 ]]; then
  echo "usage: $0 CORPUS TARGET_RUBY PATHS BUNDLE_GEMFILE safe|all" >&2
  exit 2
fi

CORPUS="$1"
TARGET_RUBY="$2"
PATHS="$3"
BUNDLE_GEMFILE="$4"
MODE="$5"
COP_SELECTORS="${COP_SELECTORS:-}"
RUBOCOP_EXTRA_ARGS="${RUBOCOP_EXTRA_ARGS:-}"
FASTCOP_EXTRA_ARGS="${FASTCOP_EXTRA_ARGS:-}"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUBY_BIN="${RUBY_BIN:-$(dirname "$(command -v ruby)")}"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/scripts/parity_results/correction}"

case "$MODE" in
  safe) CORRECTION_FLAG="-a" ;;
  all) CORRECTION_FLAG="-A" ;;
  *)
    echo "error: MODE must be safe or all" >&2
    exit 2
    ;;
esac

SELECTION_ARGS=()
if [[ -n "$COP_SELECTORS" ]]; then
  SELECTION_ARGS=(--only "$COP_SELECTORS")
fi
RUBOCOP_EXTRA_ARGV=()
if [[ -n "$RUBOCOP_EXTRA_ARGS" ]]; then
  read -r -a RUBOCOP_EXTRA_ARGV <<< "$RUBOCOP_EXTRA_ARGS"
fi
FASTCOP_EXTRA_ARGV=()
if [[ -n "$FASTCOP_EXTRA_ARGS" ]]; then
  read -r -a FASTCOP_EXTRA_ARGV <<< "$FASTCOP_EXTRA_ARGS"
fi

[[ -d "$CORPUS/.git" || -f "$CORPUS/.git" ]] || {
  echo "error: corpus is not a Git checkout: $CORPUS" >&2
  exit 2
}
[[ -f "$BUNDLE_GEMFILE" ]] || {
  echo "error: bundle Gemfile not found: $BUNDLE_GEMFILE" >&2
  exit 2
}

CORPUS="$(cd "$CORPUS" && pwd)"
BUNDLE_GEMFILE="$(cd "$(dirname "$BUNDLE_GEMFILE")" && pwd)/$(basename "$BUNDLE_GEMFILE")"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$REPO_ROOT/$OUT_DIR"
fi
OUT_DIR="$OUT_DIR/$MODE"
mkdir -p "$OUT_DIR"

"$REPO_ROOT/scripts/clean_stale_caches.sh" --quiet

IFS=',' read -r -a RUN_PATHS <<< "$PATHS"
for idx in "${!RUN_PATHS[@]}"; do
  RUN_PATHS[$idx]="${RUN_PATHS[$idx]#"${RUN_PATHS[$idx]%%[![:space:]]*}"}"
  RUN_PATHS[$idx]="${RUN_PATHS[$idx]%"${RUN_PATHS[$idx]##*[![:space:]]}"}"
  [[ -n "${RUN_PATHS[$idx]}" && -e "$CORPUS/${RUN_PATHS[$idx]}" ]] || {
    echo "error: corpus path not found: $CORPUS/${RUN_PATHS[$idx]}" >&2
    exit 2
  }
done

TEMP_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ruby-fast-cop-correction.XXXXXX")"
RUBOCOP_TREE="$TEMP_ROOT/rubocop"
FASTCOP_TREE="$TEMP_ROOT/fastcop"
cleanup() {
  git -C "$CORPUS" worktree remove --force "$RUBOCOP_TREE" >/dev/null 2>&1 || true
  git -C "$CORPUS" worktree remove --force "$FASTCOP_TREE" >/dev/null 2>&1 || true
  find "$TEMP_ROOT" -depth -delete 2>/dev/null || true
}
trap cleanup EXIT

CORPUS_SHA="$(git -C "$CORPUS" rev-parse HEAD)"
git -C "$CORPUS" worktree add --quiet --detach "$RUBOCOP_TREE" "$CORPUS_SHA"
git -C "$CORPUS" worktree add --quiet --detach "$FASTCOP_TREE" "$CORPUS_SHA"

echo ">> Building ruby-fast-cop (release)"
(cd "$REPO_ROOT" && cargo build --release --bin ruby-fast-cop --quiet)
FASTCOP="$REPO_ROOT/target/release/ruby-fast-cop"
SUPPORTED_COPS="$OUT_DIR/fastcop_supported_cops.txt"
"$FASTCOP" --list-cops > "$SUPPORTED_COPS"

TARGET_FILE_COUNT="$(
  cd "$RUBOCOP_TREE"
  find "${RUN_PATHS[@]}" -type f -name '*.rb' -print | wc -l | tr -d ' '
)"
if [[ "$TARGET_FILE_COUNT" -eq 0 ]]; then
  echo "error: selected corpus paths contain zero Ruby files" >&2
  exit 2
fi

RUBOCOP_JSON="$OUT_DIR/rubocop.json"
FASTCOP_JSON="$OUT_DIR/fastcop.json"
RUBOCOP_ERR="$OUT_DIR/rubocop.stderr.txt"
FASTCOP_ERR="$OUT_DIR/fastcop.stderr.txt"
RUBOCOP_CACHE="$TEMP_ROOT/rubocop_cache"
mkdir -p "$RUBOCOP_CACHE"

echo ">> Running RuboCop $CORRECTION_FLAG on $TARGET_FILE_COUNT Ruby files"
set +e
(
  cd "$RUBOCOP_TREE"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    bundle exec rubocop --cache-root "$RUBOCOP_CACHE" --cache false --no-color \
      --format json "$CORRECTION_FLAG" \
      ${SELECTION_ARGS[@]+"${SELECTION_ARGS[@]}"} \
      ${RUBOCOP_EXTRA_ARGV[@]+"${RUBOCOP_EXTRA_ARGV[@]}"} "${RUN_PATHS[@]}" \
      > "$RUBOCOP_JSON" 2> "$RUBOCOP_ERR"
)
RUBOCOP_STATUS=$?
set -e
if (( RUBOCOP_STATUS > 1 )); then
  echo "error: RuboCop failed with status $RUBOCOP_STATUS" >&2
  cat "$RUBOCOP_ERR" >&2
  exit "$RUBOCOP_STATUS"
fi

PATH="$RUBY_BIN:$PATH" ruby "$REPO_ROOT/scripts/validate_parity_json.rb" \
  "$RUBOCOP_JSON" "$OUT_DIR/rubocop.emacs.txt"

UNSUPPORTED_CORRECTED="$OUT_DIR/rubocop_corrected_unsupported_cops.txt"
BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" bundle exec ruby -rjson -e '
  supported = File.readlines(ARGV.fetch(1), chomp: true).to_h { |name| [name, true] }
  data = JSON.parse(File.read(ARGV.fetch(0)))
  names = data.fetch("files").flat_map { |file| file.fetch("offenses") }
              .select { |offense| offense["corrected"] }
              .map { |offense| offense.fetch("cop_name") }
              .uniq
              .reject { |name| supported[name] }
              .sort
  File.write(ARGV.fetch(2), names.join("\n") + (names.empty? ? "" : "\n"))
' "$RUBOCOP_JSON" "$SUPPORTED_COPS" "$UNSUPPORTED_CORRECTED"
if [[ -s "$UNSUPPORTED_CORRECTED" ]]; then
  echo "error: RuboCop corrected unsupported/plugin cops; native byte diff is invalid:" >&2
  cat "$UNSUPPORTED_CORRECTED" >&2
  exit 2
fi

echo ">> Running ruby-fast-cop $CORRECTION_FLAG"
set +e
(
  cd "$FASTCOP_TREE"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    "$FASTCOP" --no-warnings --format json "$CORRECTION_FLAG" \
      ${SELECTION_ARGS[@]+"${SELECTION_ARGS[@]}"} \
      ${FASTCOP_EXTRA_ARGV[@]+"${FASTCOP_EXTRA_ARGV[@]}"} "${RUN_PATHS[@]}" \
      > "$FASTCOP_JSON" 2> "$FASTCOP_ERR"
)
FASTCOP_STATUS=$?
set -e
if (( FASTCOP_STATUS > 1 )); then
  echo "error: ruby-fast-cop failed with status $FASTCOP_STATUS" >&2
  cat "$FASTCOP_ERR" >&2
  exit "$FASTCOP_STATUS"
fi

PATH="$RUBY_BIN:$PATH" ruby "$REPO_ROOT/scripts/validate_parity_json.rb" \
  "$FASTCOP_JSON" "$OUT_DIR/fastcop.emacs.txt"

git -C "$RUBOCOP_TREE" diff --name-only -- "${RUN_PATHS[@]}" \
  | LC_ALL=C sort > "$OUT_DIR/rubocop_changed_files.txt"
git -C "$FASTCOP_TREE" diff --name-only -- "${RUN_PATHS[@]}" \
  | LC_ALL=C sort > "$OUT_DIR/fastcop_changed_files.txt"

BYTE_DIFF="$OUT_DIR/corrected_bytes.diff"
: > "$BYTE_DIFF"
DIFF_STATUS=0
for path in "${RUN_PATHS[@]}"; do
  set +e
  git diff --no-index --binary -- "$RUBOCOP_TREE/$path" "$FASTCOP_TREE/$path" \
    >> "$BYTE_DIFF"
  status=$?
  set -e
  if (( status > 1 )); then
    echo "error: byte diff failed for $path" >&2
    exit "$status"
  fi
  (( status == 1 )) && DIFF_STATUS=1
done

RUBOCOP_VERSION="$(
  cd "$REPO_ROOT"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" bundle exec rubocop -V
)"
{
  echo "generated_at_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "corpus: $CORPUS"
  echo "corpus_git_sha: $CORPUS_SHA"
  echo "paths: $PATHS"
  echo "target_ruby: $TARGET_RUBY"
  echo "mode: $MODE"
  echo "cop_selectors: ${COP_SELECTORS:-effective config}"
  echo "rubocop_extra_args: ${RUBOCOP_EXTRA_ARGS:-none}"
  echo "ruby_fast_cop_extra_args: ${FASTCOP_EXTRA_ARGS:-none}"
  echo "target_ruby_file_count: $TARGET_FILE_COUNT"
  echo "ruby_fast_cop_version: $("$FASTCOP" --version)"
  echo "ruby_fast_cop_git_sha: $(git -C "$REPO_ROOT" rev-parse HEAD)"
  echo "rubocop_version: $RUBOCOP_VERSION"
  echo "rubocop_gemfile: $BUNDLE_GEMFILE"
  echo "rubocop_status: $RUBOCOP_STATUS"
  echo "ruby_fast_cop_status: $FASTCOP_STATUS"
  echo "rubocop_changed_files: $(wc -l < "$OUT_DIR/rubocop_changed_files.txt" | tr -d ' ')"
  echo "ruby_fast_cop_changed_files: $(wc -l < "$OUT_DIR/fastcop_changed_files.txt" | tr -d ' ')"
  echo "corrected_bytes_exact: $([[ "$DIFF_STATUS" -eq 0 ]] && echo true || echo false)"
} > "$OUT_DIR/metadata.txt"

if (( DIFF_STATUS == 1 )); then
  echo "error: corrected bytes differ; see $BYTE_DIFF" >&2
  exit 1
fi

echo "Corrected bytes exact ($MODE): $TARGET_FILE_COUNT Ruby files"
echo "Artifacts: $OUT_DIR"
