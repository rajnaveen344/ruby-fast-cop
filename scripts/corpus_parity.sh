#!/usr/bin/env bash
# Corpus-parity diff: runs both rubocop and ruby-fast-cop with default cops
# only against an external Ruby corpus, then prints per-cop offense-count
# divergence sorted by absolute difference.
#
# Usage: scripts/corpus_parity.sh [/path/to/corpus] [target_ruby] [subdir]
#
# Defaults: /tmp/sidekiq, 3.2, lib

set -euo pipefail

CORPUS="${1:-/tmp/sidekiq}"
TARGET_RUBY="${2:-3.2}"
SUBDIR="${3:-lib}"
BUNDLE_GEMFILE="${BUNDLE_GEMFILE:-/tmp/rubocop-repo/Gemfile}"
RUBY_BIN="${RUBY_BIN:-/opt/homebrew/opt/ruby/bin}"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="$REPO_ROOT/scripts/parity_results"
mkdir -p "$OUT_DIR"
METADATA_OUT="$OUT_DIR/metadata.txt"

if [[ ! -d "$CORPUS/$SUBDIR" ]]; then
  echo "error: $CORPUS/$SUBDIR not found" >&2
  exit 1
fi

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
FASTCOP_VERSION="$("$FASTCOP" --version 2>/dev/null || true)"
RUBOCOP_VERSION="$(
  cd "$CORPUS"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    bundle exec rubocop -V 2>/dev/null || true
)"
{
  echo "generated_at_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "corpus: $CORPUS"
  echo "subdir: $SUBDIR"
  echo "target_ruby: $TARGET_RUBY"
  echo "ruby_fast_cop_version: $FASTCOP_VERSION"
  echo "ruby_fast_cop_git_sha: $(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || true)"
  echo "rubocop_version: $RUBOCOP_VERSION"
  echo "rubocop_gemfile: $BUNDLE_GEMFILE"
  echo "rubocop_repo_git_sha: $(git -C "$RUBOCOP_REPO" rev-parse HEAD 2>/dev/null || true)"
} > "$METADATA_OUT"

# Strip any existing rubocop config in the corpus so both tools see only their
# compiled-in defaults. Backup then restore on EXIT.
BACKUP_DIR="$(mktemp -d)"
trap 'restore_config' EXIT
restore_config() {
  for f in "$BACKUP_DIR"/*; do
    [[ -f "$f" ]] || continue
    name="$(basename "$f")"
    cp "$f" "$CORPUS/$name"
  done
}
for name in .rubocop.yml .rubocop_todo.yml .standard.yml; do
  if [[ -f "$CORPUS/$name" ]]; then
    cp "$CORPUS/$name" "$BACKUP_DIR/$name"
    rm "$CORPUS/$name"
  fi
done

# Minimal shared config: same target-ruby for both, exclude common
# non-source dirs, no plugins, no inheritance.
cat > "$CORPUS/.rubocop.yml" <<EOF
AllCops:
  TargetRubyVersion: $TARGET_RUBY
  NewCops: enable
  DisabledByDefault: false
  SuggestExtensions: false
  Exclude:
    - 'tmp/**/*'
    - 'vendor/**/*'
    - 'node_modules/**/*'
    - 'test/**/*'
    - 'spec/**/*'
    - 'bin/**/*'
EOF

RUBOCOP_OUT="$OUT_DIR/rubocop.emacs.txt"
FASTCOP_OUT="$OUT_DIR/fastcop.emacs.txt"

echo ">> Running rubocop on $CORPUS/$SUBDIR"
(
  cd "$CORPUS"
  BUNDLE_GEMFILE="$BUNDLE_GEMFILE" PATH="$RUBY_BIN:$PATH" \
    bundle exec rubocop --cache false --no-color -f emacs "$SUBDIR" \
    > "$RUBOCOP_OUT" 2>/dev/null || true
)

echo ">> Running ruby-fast-cop on $CORPUS/$SUBDIR"
(
  cd "$CORPUS"
  "$FASTCOP" --no-warnings -f emacs "$SUBDIR" > "$FASTCOP_OUT" 2>/dev/null || true
)

# Both formats: path:line:col: SEV: [Correctable] Cop/Name: message
# Splitting on ': ' yields: $1=path:line:col, $2=SEV, $3=Cop/Name (or
# "[Correctable] Cop/Name"), $4..=msg. Strip the optional "[Correctable] "
# prefix so the rubocop and fast-cop counts line up.
extract_counts() {
  local file="$1"
  awk -F': ' '
    {
      if (NF >= 3 && $2 ~ /^[CWEIF]$/) {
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

echo ""
echo "==== Per-cop offense counts (sorted by |diff| descending) ===="
# join → "cop\trubocop_count\tfastcop_count" (0 when missing)
join -t $'\t' -a1 -a2 -e 0 -o '0,1.2,2.2' "$RUBOCOP_COUNTS" "$FASTCOP_COUNTS" \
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
echo "rubocop  total offenses: $RUBOCOP_TOTAL"
echo "fast-cop total offenses: $FASTCOP_TOTAL"
echo "diff:                    $(( RUBOCOP_TOTAL - FASTCOP_TOTAL ))"

echo ""
echo "Artifacts in $OUT_DIR/"
echo "Metadata in $METADATA_OUT"

echo ""
"$REPO_ROOT/scripts/corpus_diff.sh" "$RUBOCOP_OUT" "$FASTCOP_OUT" "$SUBDIR" "$OUT_DIR"
