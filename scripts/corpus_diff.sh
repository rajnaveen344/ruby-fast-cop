#!/usr/bin/env bash
# Exact offense-set diff for corpus parity artifacts.
#
# Inputs are RuboCop and ruby-fast-cop emacs-format outputs. The comparison key
# is path + line + column + cop; messages are retained for triage output but are
# not part of matching, because equivalent diagnostics may word messages
# slightly differently.
#
# Usage:
#   scripts/corpus_diff.sh [rubocop.emacs.txt] [fastcop.emacs.txt] [subdir] [out_dir] [supported_cops.txt]
#
# Defaults:
#   scripts/parity_results/rubocop.emacs.txt
#   scripts/parity_results/fastcop.emacs.txt
#   lib
#   scripts/parity_results

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${4:-$REPO_ROOT/scripts/parity_results}"
RUBOCOP_OUT="${1:-$OUT_DIR/rubocop.emacs.txt}"
FASTCOP_OUT="${2:-$OUT_DIR/fastcop.emacs.txt}"
SUBDIR="${3:-lib}"
SUPPORTED_COPS="${5:-}"

if [[ ! -f "$RUBOCOP_OUT" ]]; then
  echo "error: RuboCop output not found: $RUBOCOP_OUT" >&2
  exit 1
fi

if [[ ! -f "$FASTCOP_OUT" ]]; then
  echo "error: ruby-fast-cop output not found: $FASTCOP_OUT" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

normalize_records() {
  local input="$1"
  local output="$2"
  local col_delta="$3"

  awk -v subdir="$SUBDIR" -v col_delta="$col_delta" -F': ' '
    BEGIN {
      split(subdir, subdirs, ",")
      for (i in subdirs) {
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", subdirs[i])
      }
    }

    function normalize_path(path, marker, idx) {
      gsub(/^\.\//, "", path)
      for (i in subdirs) {
        if (subdirs[i] == "" || subdirs[i] == ".") {
          continue
        }
        marker = "/" subdirs[i] "/"
        idx = index(path, marker)
        if (idx > 0) {
          path = substr(path, idx + 1)
          break
        }
      }
      return path
    }

    {
      if (NF < 3 || $2 !~ /^[CWEIFR]$/) {
        next
      }

      prefix = $1
      if (prefix !~ /:[0-9]+:[0-9]+$/) {
        next
      }

      col = prefix
      sub(/^.*:/, "", col)
      col += col_delta
      if (col < 0) {
        col = 0
      }
      path_and_line = prefix
      sub(/:[0-9]+$/, "", path_and_line)
      line = path_and_line
      sub(/^.*:/, "", line)
      path = path_and_line
      sub(/:[0-9]+$/, "", path)
      if (path == "") {
        next
      }

      cop = $3
      sub(/^\[Correctable\] /, "", cop)
      split(cop, cop_parts, " ")
      cop = cop_parts[1]
      if (cop !~ /^[A-Z][A-Za-z]+\/[A-Z][A-Za-z0-9]+$/) {
        next
      }

      msg = ""
      for (i = 4; i <= NF; i++) {
        if (i > 4) {
          msg = msg ": "
        }
        msg = msg $i
      }

      print normalize_path(path) "\t" line "\t" col "\t" cop "\t" msg
    }
  ' "$input" | sort -u > "$output"
}

normalize_records "$RUBOCOP_OUT" "$TMP_DIR/rubocop.records" -1
normalize_records "$FASTCOP_OUT" "$TMP_DIR/fastcop.records" -1

cut -f1-4 "$TMP_DIR/rubocop.records" | sort -u > "$TMP_DIR/rubocop.keys"
cut -f1-4 "$TMP_DIR/fastcop.records" | sort -u > "$TMP_DIR/fastcop.keys"

comm -23 "$TMP_DIR/rubocop.keys" "$TMP_DIR/fastcop.keys" > "$TMP_DIR/false_negative.keys"
comm -13 "$TMP_DIR/rubocop.keys" "$TMP_DIR/fastcop.keys" > "$TMP_DIR/false_positive.keys"
comm -12 "$TMP_DIR/rubocop.keys" "$TMP_DIR/fastcop.keys" > "$TMP_DIR/matched.keys"

if [[ -n "$SUPPORTED_COPS" && -f "$SUPPORTED_COPS" ]]; then
  awk -F'\t' '
    NR == FNR { supported[$1] = 1; next }
    !($4 in supported)
  ' "$SUPPORTED_COPS" "$TMP_DIR/false_negative.keys" > "$TMP_DIR/unsupported_by_cop.keys"

  # A supported directive cop can report about an unsupported plugin cop.
  # ruby-fast-cop deliberately cannot prove such a disable redundant without
  # executing that plugin cop, so account for the diagnostic as plugin-derived.
  awk -F'\t' '
    NR == FNR {
      wanted[$1 "\t" $2 "\t" $3 "\t" $4] = 1
      next
    }
    {
      key = $1 "\t" $2 "\t" $3 "\t" $4
      if (!(key in wanted) || $4 != "Lint/RedundantCopDisableDirective") {
        next
      }
      message = $5
      if (message !~ /^Unnecessary disabling of `/) {
        next
      }
      sub(/^Unnecessary disabling of `/, "", message)
      sub(/`.*/, "", message)
      split(message, parts, "/")
      dept = parts[1]
      if (dept != "Bundler" && dept != "Gemspec" && dept != "Layout" &&
          dept != "Lint" && dept != "Metrics" && dept != "Migration" &&
          dept != "Naming" && dept != "Security" && dept != "Style") {
        print key
      }
    }
  ' "$TMP_DIR/false_negative.keys" "$TMP_DIR/rubocop.records" \
    > "$TMP_DIR/unsupported_dependency.keys"

  sort -u "$TMP_DIR/unsupported_by_cop.keys" "$TMP_DIR/unsupported_dependency.keys" \
    > "$TMP_DIR/unsupported_or_custom.keys"
  comm -23 "$TMP_DIR/false_negative.keys" "$TMP_DIR/unsupported_or_custom.keys" \
    > "$TMP_DIR/core_false_negative.keys"
else
  cp "$TMP_DIR/false_negative.keys" "$TMP_DIR/core_false_negative.keys"
  : > "$TMP_DIR/unsupported_or_custom.keys"
fi

emit_records_for_keys() {
  local keys="$1"
  local records="$2"
  local output="$3"

  awk -F'\t' '
    NR == FNR {
      wanted[$1 "\t" $2 "\t" $3 "\t" $4] = 1
      next
    }
    {
      key = $1 "\t" $2 "\t" $3 "\t" $4
      if (key in wanted) {
        print
      }
    }
  ' "$keys" "$records" > "$output"
}

emit_records_for_keys "$TMP_DIR/core_false_negative.keys" "$TMP_DIR/rubocop.records" "$OUT_DIR/false_negatives.tsv"
emit_records_for_keys "$TMP_DIR/unsupported_or_custom.keys" "$TMP_DIR/rubocop.records" "$OUT_DIR/unsupported_or_custom.tsv"
emit_records_for_keys "$TMP_DIR/false_positive.keys" "$TMP_DIR/fastcop.records" "$OUT_DIR/false_positives.tsv"
emit_records_for_keys "$TMP_DIR/matched.keys" "$TMP_DIR/rubocop.records" "$OUT_DIR/matched.tsv"

{
  printf "cop\tfalse_negatives\tfalse_positives\tmatched\n"
  awk -F'\t' '
    FILENAME == ARGV[1] { fn[$4]++; cops[$4] = 1; next }
    FILENAME == ARGV[2] { fp[$4]++; cops[$4] = 1; next }
    FILENAME == ARGV[3] { matched[$4]++; cops[$4] = 1; next }
    END {
      for (cop in cops) {
        printf "%s\t%d\t%d\t%d\n", cop, fn[cop] + 0, fp[cop] + 0, matched[cop] + 0
      }
    }
  ' "$OUT_DIR/false_negatives.tsv" "$OUT_DIR/false_positives.tsv" "$OUT_DIR/matched.tsv" \
    | sort -t $'\t' -k2,2nr -k3,3nr -k1,1
} > "$OUT_DIR/offense_set_summary.tsv"

{
  printf "cop\tunsupported_or_custom\n"
  awk -F'\t' '{ counts[$4]++ } END { for (cop in counts) printf "%s\t%d\n", cop, counts[cop] }' \
    "$OUT_DIR/unsupported_or_custom.tsv" | sort -t $'\t' -k2,2nr -k1,1
} > "$OUT_DIR/unsupported_or_custom_summary.tsv"

FN_TOTAL=$(wc -l < "$OUT_DIR/false_negatives.tsv" | tr -d ' ')
FP_TOTAL=$(wc -l < "$OUT_DIR/false_positives.tsv" | tr -d ' ')
MATCHED_TOTAL=$(wc -l < "$OUT_DIR/matched.tsv" | tr -d ' ')
UNSUPPORTED_TOTAL=$(wc -l < "$OUT_DIR/unsupported_or_custom.tsv" | tr -d ' ')

echo "==== Exact offense-set diff ===="
echo "matched:         $MATCHED_TOTAL"
echo "false negatives: $FN_TOTAL (rubocop-only, implemented cops)"
echo "false positives: $FP_TOTAL (fast-cop-only)"
echo "unsupported/custom rubocop-only: $UNSUPPORTED_TOTAL"
echo ""
echo "Top cops by false negatives:"
awk -F'\t' 'NR > 1 && $2 > 0 { printf "%-45s %8d\n", $1, $2 }' "$OUT_DIR/offense_set_summary.tsv" | head -10
echo ""
echo "Top cops by false positives:"
awk -F'\t' 'NR > 1 && $3 > 0 { printf "%-45s %8d\n", $1, $3 }' "$OUT_DIR/offense_set_summary.tsv" \
  | sort -k2,2nr | head -10
echo ""
echo "Top unsupported/custom RuboCop-only cops:"
awk -F'\t' 'NR > 1 && $2 > 0 { printf "%-45s %8d\n", $1, $2 }' "$OUT_DIR/unsupported_or_custom_summary.tsv" | head -10
echo ""
echo "Artifacts:"
echo "  $OUT_DIR/false_negatives.tsv"
echo "  $OUT_DIR/false_positives.tsv"
echo "  $OUT_DIR/unsupported_or_custom.tsv"
echo "  $OUT_DIR/unsupported_or_custom_summary.tsv"
echo "  $OUT_DIR/matched.tsv"
echo "  $OUT_DIR/offense_set_summary.tsv"

if [[ "${FAIL_ON_DIFF:-0}" == "1" ]] && (( FN_TOTAL > 0 || FP_TOTAL > 0 )); then
  echo "error: exact corpus parity failed: $FN_TOTAL false negatives, $FP_TOTAL false positives" >&2
  exit 1
fi
