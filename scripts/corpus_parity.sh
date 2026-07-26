#!/usr/bin/env bash
# Corpus-parity diff: runs both rubocop and ruby-fast-cop against an external
# Ruby corpus, then prints per-cop offense-count divergence sorted by absolute
# difference. Preserves corpus RuboCop config as-is.
#
# Usage: scripts/corpus_parity.sh [/path/to/corpus] [target_ruby_for_metadata] [subdir_or_comma_paths] [rubocop_bundle_gemfile]
#
# Defaults: /tmp/sidekiq, 3.2, lib, $BUNDLE_GEMFILE or /tmp/rubocop-repo/Gemfile

set -euo pipefail

CORPUS="${1:-/tmp/sidekiq}"
TARGET_RUBY="${2:-3.2}"
SUBDIR="${3:-lib}"
BUNDLE_GEMFILE="${4:-${BUNDLE_GEMFILE:-/tmp/rubocop-repo/Gemfile}}"
RUBY_BIN="${RUBY_BIN:-$(dirname "$(command -v ruby)")}"
RUBOCOP_EXTRA_ARGS="${RUBOCOP_EXTRA_ARGS:-}"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
"$REPO_ROOT/scripts/clean_stale_caches.sh" --quiet
OUT_DIR="${OUT_DIR:-$REPO_ROOT/scripts/parity_results}"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$REPO_ROOT/$OUT_DIR"
fi
if [[ "$BUNDLE_GEMFILE" != /* ]]; then
  BUNDLE_GEMFILE="$REPO_ROOT/$BUNDLE_GEMFILE"
fi
mkdir -p "$OUT_DIR"
METADATA_OUT="$OUT_DIR/metadata.txt"
RUBOCOP_CACHE_ROOT="${RUBOCOP_CACHE_ROOT:-$OUT_DIR/rubocop_cache}"
mkdir -p "$RUBOCOP_CACHE_ROOT"

IFS=',' read -r -a RUN_PATHS <<< "$SUBDIR"
RUBOCOP_EXTRA_ARGV=()
if [[ -n "$RUBOCOP_EXTRA_ARGS" ]]; then
  read -r -a RUBOCOP_EXTRA_ARGV <<< "$RUBOCOP_EXTRA_ARGS"
fi
for idx in "${!RUN_PATHS[@]}"; do
  RUN_PATHS[$idx]="${RUN_PATHS[$idx]#"${RUN_PATHS[$idx]%%[![:space:]]*}"}"
  RUN_PATHS[$idx]="${RUN_PATHS[$idx]%"${RUN_PATHS[$idx]##*[![:space:]]}"}"
  if [[ ! -e "$CORPUS/${RUN_PATHS[$idx]}" ]]; then
    echo "error: $CORPUS/${RUN_PATHS[$idx]} not found" >&2
    exit 1
  fi
done

if [[ ! -d "$BUNDLE_GEMFILE" && ! -f "$BUNDLE_GEMFILE" ]]; then
  echo "error: BUNDLE_GEMFILE=$BUNDLE_GEMFILE not found (clone rubocop repo first)" >&2
  exit 1
fi

echo ">> Building ruby-fast-cop (release)"
(cd "$REPO_ROOT" && cargo build --release --bin ruby-fast-cop --quiet)
FASTCOP="$REPO_ROOT/target/release/ruby-fast-cop"

if [[ -d "$BUNDLE_GEMFILE" ]]; then
  RUBOCOP_REPO="$(cd "$BUNDLE_GEMFILE" && pwd)"
else
  RUBOCOP_REPO="$(cd "$(dirname "$BUNDLE_GEMFILE")" && pwd)"
fi
git_sha_or_unavailable() {
  local repo="$1"
  git -C "$repo" rev-parse HEAD 2>/dev/null || echo "unavailable (not a git checkout)"
}
FASTCOP_VERSION="$("$FASTCOP" --version 2>/dev/null || true)"
RUBOCOP_VERSION_ERR="$OUT_DIR/rubocop_version.stderr.txt"
if ! RUBOCOP_VERSION="$(
  cd "$CORPUS"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    bundle exec rubocop --cache-root "$RUBOCOP_CACHE_ROOT" -V 2>"$RUBOCOP_VERSION_ERR"
)"; then
  echo "error: rubocop -V failed (stderr in $RUBOCOP_VERSION_ERR)" >&2
  cat "$RUBOCOP_VERSION_ERR" >&2
  exit 1
fi
{
  echo "generated_at_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "corpus: $CORPUS"
  echo "subdir: $SUBDIR"
  echo "config_mode: real"
  echo "target_ruby: $TARGET_RUBY"
  echo "ruby_fast_cop_version: $FASTCOP_VERSION"
  echo "ruby_fast_cop_git_sha: $(git_sha_or_unavailable "$REPO_ROOT")"
  echo "rubocop_version: $RUBOCOP_VERSION"
  echo "rubocop_gemfile: $BUNDLE_GEMFILE"
  echo "rubocop_extra_args: ${RUBOCOP_EXTRA_ARGS:-none}"
  echo "rubocop_repo_git_sha: $(git_sha_or_unavailable "$RUBOCOP_REPO")"
  echo "rubocop_cache_root: $RUBOCOP_CACHE_ROOT"
} > "$METADATA_OUT"

echo ">> Using corpus RuboCop config as-is"

RUBOCOP_JSON="$OUT_DIR/rubocop.json"
FASTCOP_JSON="$OUT_DIR/fastcop.json"
RUBOCOP_OUT="$OUT_DIR/rubocop.emacs.txt"
FASTCOP_OUT="$OUT_DIR/fastcop.emacs.txt"
RUBOCOP_ERR="$OUT_DIR/rubocop.stderr.txt"
FASTCOP_ERR="$OUT_DIR/fastcop.stderr.txt"
SUPPORTED_COPS="$OUT_DIR/fastcop_supported_cops.txt"
"$FASTCOP" --list-cops > "$SUPPORTED_COPS"

echo ">> Running rubocop on $CORPUS/$SUBDIR"
set +e
(
  cd "$CORPUS"
  if [[ -n "$RUBOCOP_EXTRA_ARGS" ]]; then
    BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
      bundle exec rubocop --cache-root "$RUBOCOP_CACHE_ROOT" --cache false --no-color -f json "${RUBOCOP_EXTRA_ARGV[@]}" "${RUN_PATHS[@]}" \
      > "$RUBOCOP_JSON" 2>"$RUBOCOP_ERR"
  else
    BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
      bundle exec rubocop --cache-root "$RUBOCOP_CACHE_ROOT" --cache false --no-color -f json "${RUN_PATHS[@]}" \
      > "$RUBOCOP_JSON" 2>"$RUBOCOP_ERR"
  fi
)
RUBOCOP_STATUS=$?
set -e
if (( RUBOCOP_STATUS > 1 )); then
  echo "error: rubocop failed with status $RUBOCOP_STATUS (stderr in $RUBOCOP_ERR)" >&2
  cat "$RUBOCOP_ERR" >&2
  exit "$RUBOCOP_STATUS"
fi

echo ">> Running ruby-fast-cop on $CORPUS/$SUBDIR"
set +e
(
  cd "$CORPUS"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    "$FASTCOP" --no-warnings -f json "${RUN_PATHS[@]}" > "$FASTCOP_JSON" 2>"$FASTCOP_ERR"
)
FASTCOP_STATUS=$?
set -e
if (( FASTCOP_STATUS > 1 )); then
  echo "error: ruby-fast-cop failed with status $FASTCOP_STATUS (stderr in $FASTCOP_ERR)" >&2
  cat "$FASTCOP_ERR" >&2
  exit "$FASTCOP_STATUS"
fi

echo ">> Validating parity records and inspected-file counts"
PATH="$RUBY_BIN:$PATH" ruby "$REPO_ROOT/scripts/validate_parity_json.rb" "$RUBOCOP_JSON" "$RUBOCOP_OUT"
PATH="$RUBY_BIN:$PATH" ruby "$REPO_ROOT/scripts/validate_parity_json.rb" "$FASTCOP_JSON" "$FASTCOP_OUT"

# Both formats: path:line:col: SEV: [Correctable] Cop/Name: message
# Splitting on ': ' yields: $1=path:line:col, $2=SEV, $3=Cop/Name (or
# "[Correctable] Cop/Name"), $4..=msg. Strip the optional "[Correctable] "
# prefix so the rubocop and fast-cop counts line up.
extract_counts() {
  local file="$1"
  awk -F': ' '
    {
      if (NF >= 3 && $2 ~ /^[CRWEIF]$/) {
        cop = $3
        sub(/^\[Correctable\] /, "", cop)
        if (cop ~ /^[A-Z][A-Za-z]+\/[A-Z][A-Za-z0-9]+/) {
          print cop
        }
      }
    }
  ' "$file" | sort | uniq -c | awk '{print $2"\t"$1}' | sort
}

RUBOCOP_COUNTS="$OUT_DIR/rubocop_counts.tsv"
FASTCOP_COUNTS="$OUT_DIR/fastcop_counts.tsv"
extract_counts "$RUBOCOP_OUT" > "$RUBOCOP_COUNTS"
extract_counts "$FASTCOP_OUT" > "$FASTCOP_COUNTS"

CORE_RUBOCOP_COUNTS="$OUT_DIR/rubocop_counts.core.tsv"
CORE_FASTCOP_COUNTS="$OUT_DIR/fastcop_counts.core.tsv"
UNSUPPORTED_RUBOCOP_COUNTS="$OUT_DIR/rubocop_counts.unsupported.tsv"
awk -F'\t' 'NR == FNR { supported[$1] = 1; next } $1 in supported' "$SUPPORTED_COPS" "$RUBOCOP_COUNTS" > "$CORE_RUBOCOP_COUNTS"
awk -F'\t' 'NR == FNR { supported[$1] = 1; next } $1 in supported' "$SUPPORTED_COPS" "$FASTCOP_COUNTS" > "$CORE_FASTCOP_COUNTS"
awk -F'\t' 'NR == FNR { supported[$1] = 1; next } !($1 in supported)' "$SUPPORTED_COPS" "$RUBOCOP_COUNTS" > "$UNSUPPORTED_RUBOCOP_COUNTS"

echo ""
echo "==== Per-cop offense counts for implemented cops (sorted by |diff| descending) ===="
# join → "cop\trubocop_count\tfastcop_count" (0 when missing)
join -t $'\t' -a1 -a2 -e 0 -o '0,1.2,2.2' "$CORE_RUBOCOP_COUNTS" "$CORE_FASTCOP_COUNTS" \
  | awk -F'\t' '{
      r = $2 + 0; f = $3 + 0;
      d = r - f; ad = d < 0 ? -d : d;
      # absdiff first as numeric key, then formatted row
      printf "%010d\t%-50s\t%10d\t%10d\t%+10d\n", ad, $1, r, f, d
    }' \
  | sort -r \
  | awk -F'\t' 'BEGIN {
      printf "%-50s %10s %10s %10s\n", "Cop", "rubocop", "fast-cop", "diff"
      print "------------------------------------------------------------------------------------"
    }
    {
      printf "%-50s %10d %10d %+10d\n", $2, $3, $4, $5
    }' \
  > "$OUT_DIR/diff.txt"

cat "$OUT_DIR/diff.txt" | head -40
echo "..."
echo "(full output in $OUT_DIR/diff.txt)"

echo ""
echo "==== Summary ===="
RUBOCOP_TOTAL=$(awk -F'\t' '{s += $2} END {print s+0}' "$RUBOCOP_COUNTS")
FASTCOP_TOTAL=$(awk -F'\t' '{s += $2} END {print s+0}' "$FASTCOP_COUNTS")
CORE_RUBOCOP_TOTAL=$(awk -F'\t' '{s += $2} END {print s+0}' "$CORE_RUBOCOP_COUNTS")
CORE_FASTCOP_TOTAL=$(awk -F'\t' '{s += $2} END {print s+0}' "$CORE_FASTCOP_COUNTS")
UNSUPPORTED_RUBOCOP_TOTAL=$(awk -F'\t' '{s += $2} END {print s+0}' "$UNSUPPORTED_RUBOCOP_COUNTS")
echo "rubocop  total offenses:       $RUBOCOP_TOTAL"
echo "fast-cop total offenses:       $FASTCOP_TOTAL"
echo "implemented rubocop offenses:  $CORE_RUBOCOP_TOTAL"
echo "implemented fast-cop offenses: $CORE_FASTCOP_TOTAL"
echo "implemented diff:              $(( CORE_RUBOCOP_TOTAL - CORE_FASTCOP_TOTAL ))"
echo "unsupported/custom rubocop:    $UNSUPPORTED_RUBOCOP_TOTAL"

echo ""
echo "Artifacts in $OUT_DIR/"
echo "Metadata in $METADATA_OUT"

echo ""
"$REPO_ROOT/scripts/corpus_diff.sh" "$RUBOCOP_OUT" "$FASTCOP_OUT" "$SUBDIR" "$OUT_DIR" "$SUPPORTED_COPS"
