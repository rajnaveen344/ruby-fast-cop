#!/usr/bin/env bash
# P0 crash sweep: run ruby-fast-cop on pinned real-world corpora and fail only
# on infrastructure/crash signals, not on ordinary lint offenses.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
"$REPO_ROOT/scripts/clean_stale_caches.sh" --quiet
TARGETS_FILE="${TARGETS_FILE:-$REPO_ROOT/scripts/corpus_targets.tsv}"
CORPUS_ROOT="${CORPUS_ROOT:-/tmp/ruby-fast-cop-corpora}"
OUT_ROOT="${OUT_ROOT:-$REPO_ROOT/scripts/parity_results/p0_crash}"
FETCH=0
INCLUDE_HEAVY=0
LIST_ONLY=0
declare -a TARGET_FILTER=()

usage() {
  cat <<'USAGE'
Usage: scripts/corpus_crash_sweep.sh [options]

Options:
  --fetch             Clone/fetch pinned corpora into CORPUS_ROOT before running
  --include-heavy     Include tier=heavy targets such as GitLab
  --target NAME       Run one target; may be repeated
  --list              Print configured targets and exit
  -h, --help          Show this help

Env:
  TARGETS_FILE        TSV manifest (default: scripts/corpus_targets.tsv)
  CORPUS_ROOT         Checkout root (default: /tmp/ruby-fast-cop-corpora)
  OUT_ROOT            Artifact root (default: scripts/parity_results/p0_crash)
USAGE
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --fetch)
      FETCH=1
      shift
      ;;
    --include-heavy)
      INCLUDE_HEAVY=1
      shift
      ;;
    --target)
      if [[ $# -lt 2 ]]; then
        echo "error: --target requires a name" >&2
        exit 2
      fi
      TARGET_FILTER+=("$2")
      shift 2
      ;;
    --list)
      LIST_ONLY=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! -f "$TARGETS_FILE" ]]; then
  echo "error: targets file not found: $TARGETS_FILE" >&2
  exit 1
fi

target_selected() {
  local name="$1"
  if [[ ${#TARGET_FILTER[@]} -eq 0 ]]; then
    return 0
  fi
  local wanted
  for wanted in "${TARGET_FILTER[@]}"; do
    [[ "$wanted" == "$name" ]] && return 0
  done
  return 1
}

read_targets() {
  awk -F'\t' '
    NF == 0 || $0 ~ /^#/ { next }
    NF != 10 {
      printf "error: malformed target row: %s\n", $0 > "/dev/stderr"
      exit 2
    }
    { print }
  ' "$TARGETS_FILE"
}

if [[ "$LIST_ONLY" -eq 1 ]]; then
  printf "%-12s %-7s %-11s %s\n" "name" "tier" "ruby" "paths"
  while IFS=$'\t' read -r name _url _fetch_ref _checkout_ref target_ruby paths tier _notes _bundle_gemfile _rubocop_extra_args; do
    if [[ "$tier" == "heavy" && "$INCLUDE_HEAVY" -ne 1 ]]; then
      continue
    fi
    target_selected "$name" || continue
    printf "%-12s %-7s %-11s %s\n" "$name" "$tier" "$target_ruby" "$paths"
  done < <(read_targets)
  exit 0
fi

mkdir -p "$CORPUS_ROOT" "$OUT_ROOT"

echo ">> Building ruby-fast-cop (release)"
BUILD_ERR="$OUT_ROOT/cargo_build.stderr.txt"
if ! (cd "$REPO_ROOT" && cargo build --release --bin ruby-fast-cop --quiet 2> "$BUILD_ERR"); then
  echo "error: cargo build failed (stderr in $BUILD_ERR)" >&2
  cat "$BUILD_ERR" >&2
  exit 1
fi
FASTCOP="$REPO_ROOT/target/release/ruby-fast-cop"
FASTCOP_VERSION="$("$FASTCOP" --version 2>/dev/null || true)"
FASTCOP_SHA="$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || echo unavailable)"

SUMMARY="$OUT_ROOT/summary.tsv"
printf "target\ttier\tstatus\texit_code\toffenses\tsha\tartifacts\n" > "$SUMMARY"

failures=0
ran=0

while IFS=$'\t' read -r name url fetch_ref checkout_ref target_ruby paths tier notes bundle_gemfile _rubocop_extra_args; do
  if [[ "$tier" == "heavy" && "$INCLUDE_HEAVY" -ne 1 ]]; then
    echo ">> Skipping $name (heavy; pass --include-heavy)"
    continue
  fi
  if ! target_selected "$name"; then
    continue
  fi

  ran=$((ran + 1))
  corpus_dir="$CORPUS_ROOT/$name"
  out_dir="$OUT_ROOT/$name"
  mkdir -p "$out_dir"

  if [[ "$FETCH" -eq 1 ]]; then
    if [[ ! -d "$corpus_dir/.git" ]]; then
      echo ">> Cloning $name"
      git clone --filter=blob:none --no-checkout "$url" "$corpus_dir"
    else
      echo ">> Fetching $name"
    fi
    git -C "$corpus_dir" fetch --depth=1 origin "$checkout_ref"
    git -C "$corpus_dir" checkout --detach "$checkout_ref" >/dev/null
  fi

  if [[ ! -d "$corpus_dir/.git" ]]; then
    echo "error: missing checkout for $name at $corpus_dir (rerun with --fetch)" >&2
    failures=$((failures + 1))
    printf "%s\t%s\tmissing_checkout\t127\t0\t%s\t%s\n" "$name" "$tier" "$checkout_ref" "$out_dir" >> "$SUMMARY"
    continue
  fi

  actual_sha="$(git -C "$corpus_dir" rev-parse HEAD 2>/dev/null || echo unavailable)"
  if [[ "$actual_sha" != "$checkout_ref" ]]; then
    echo "error: $name at $actual_sha, expected $checkout_ref (rerun with --fetch)" >&2
    failures=$((failures + 1))
    printf "%s\t%s\twrong_sha\t127\t0\t%s\t%s\n" "$name" "$tier" "$actual_sha" "$out_dir" >> "$SUMMARY"
    continue
  fi

  IFS=',' read -r -a path_args <<< "$paths"
  for idx in "${!path_args[@]}"; do
    path_args[$idx]="${path_args[$idx]#"${path_args[$idx]%%[![:space:]]*}"}"
    path_args[$idx]="${path_args[$idx]%"${path_args[$idx]##*[![:space:]]}"}"
    if [[ ! -e "$corpus_dir/${path_args[$idx]}" ]]; then
      echo "error: $name path missing: ${path_args[$idx]}" >&2
      failures=$((failures + 1))
      printf "%s\t%s\tmissing_path\t127\t0\t%s\t%s\n" "$name" "$tier" "$actual_sha" "$out_dir" >> "$SUMMARY"
      continue 2
    fi
  done

  stdout="$out_dir/fastcop.emacs.txt"
  stderr="$out_dir/fastcop.stderr.txt"
  metadata="$out_dir/metadata.txt"
  bundle_path=""
  if [[ -n "${bundle_gemfile:-}" ]]; then
    bundle_path="$bundle_gemfile"
    if [[ "$bundle_path" != /* ]]; then
      bundle_path="$REPO_ROOT/$bundle_path"
    fi
    if [[ ! -f "$bundle_path" ]]; then
      echo "error: $name bundle missing: $bundle_path" >&2
      failures=$((failures + 1))
      printf "%s\t%s\tmissing_bundle\t127\t0\t%s\t%s\n" "$name" "$tier" "$actual_sha" "$out_dir" >> "$SUMMARY"
      continue
    fi
  fi
  {
    echo "generated_at_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "target: $name"
    echo "tier: $tier"
    echo "notes: $notes"
    echo "corpus_url: $url"
    echo "fetch_ref: $fetch_ref"
    echo "checkout_ref: $checkout_ref"
    echo "actual_sha: $actual_sha"
    echo "target_ruby: $target_ruby"
    echo "paths: $paths"
    echo "bundle_gemfile: ${bundle_path:-none}"
    echo "ruby_fast_cop_version: $FASTCOP_VERSION"
    echo "ruby_fast_cop_git_sha: $FASTCOP_SHA"
  } > "$metadata"

  echo ">> Running $name crash sweep ($paths)"
  set +e
  (
    cd "$corpus_dir"
    if [[ -n "$bundle_path" ]]; then
      BUNDLE_GEMFILE="$bundle_path" "$FASTCOP" --no-warnings -f emacs "${path_args[@]}" > "$stdout" 2> "$stderr"
    else
      "$FASTCOP" --no-warnings -f emacs "${path_args[@]}" > "$stdout" 2> "$stderr"
    fi
  )
  status=$?
  set -e

  offenses=$(awk -F': ' 'NF >= 3 && $2 ~ /^[CWEIFR]$/ { count++ } END { print count + 0 }' "$stdout")
  result="ok"
  if (( status > 1 )); then
    result="crash_status"
  elif grep -Eiq "thread '.+' panicked|panicked at|stack backtrace|panic" "$stderr"; then
    result="panic_stderr"
  fi

  printf "%s\t%s\t%s\t%d\t%d\t%s\t%s\n" "$name" "$tier" "$result" "$status" "$offenses" "$actual_sha" "$out_dir" >> "$SUMMARY"

  if [[ "$result" != "ok" ]]; then
    failures=$((failures + 1))
    echo "!! $name failed: $result (stderr: $stderr)" >&2
  else
    echo ">> $name ok: exit=$status offenses=$offenses"
  fi
done < <(read_targets)

if [[ "$ran" -eq 0 ]]; then
  echo "error: no targets selected" >&2
  exit 2
fi

echo ""
echo "Summary: $SUMMARY"
column -t -s $'\t' "$SUMMARY" 2>/dev/null || cat "$SUMMARY"

if (( failures > 0 )); then
  exit 1
fi
