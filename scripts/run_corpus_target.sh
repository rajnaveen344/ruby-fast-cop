#!/usr/bin/env bash
# Fetch one pinned corpus, install its locked RuboCop bundle, and require exact
# supported-cop offense parity.

set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 TARGET_NAME" >&2
  exit 2
fi

TARGET_NAME="$1"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGETS_FILE="${TARGETS_FILE:-$REPO_ROOT/scripts/corpus_targets.tsv}"
CORPUS_ROOT="${CORPUS_ROOT:-/tmp/ruby-fast-cop-corpora}"
OUT_ROOT="${OUT_ROOT:-$REPO_ROOT/scripts/parity_results/ci}"

row="$(
  awk -F'\t' -v target="$TARGET_NAME" '
    NF == 0 || $0 ~ /^#/ { next }
    NF != 10 {
      printf "error: malformed target row: %s\n", $0 > "/dev/stderr"
      exit 2
    }
    $1 == target { print; matches++ }
    END {
      if (matches != 1) {
        printf "error: expected exactly one target named %s, found %d\n", target, matches > "/dev/stderr"
        exit 2
      }
    }
  ' "$TARGETS_FILE"
)"

IFS=$'\t' read -r name url _fetch_ref checkout_ref target_ruby paths tier _notes bundle_gemfile rubocop_extra_args <<< "$row"
if [[ "$tier" == "heavy" && "${INCLUDE_HEAVY:-0}" != "1" ]]; then
  echo "error: $name is heavy; set INCLUDE_HEAVY=1 to run it" >&2
  exit 2
fi

corpus_dir="$CORPUS_ROOT/$name"
mkdir -p "$CORPUS_ROOT" "$OUT_ROOT"
if [[ ! -d "$corpus_dir/.git" ]]; then
  git clone --filter=blob:none --no-checkout "$url" "$corpus_dir"
fi
git -C "$corpus_dir" fetch --depth=1 origin "$checkout_ref"
git -C "$corpus_dir" checkout --detach --force "$checkout_ref"
if [[ -n "$(git -C "$corpus_dir" status --porcelain)" ]]; then
  echo "error: managed corpus checkout is dirty: $corpus_dir" >&2
  exit 2
fi

bundle_path="$bundle_gemfile"
if [[ "$bundle_path" != /* ]]; then
  bundle_path="$REPO_ROOT/$bundle_path"
fi
if [[ ! -f "$bundle_path" || ! -f "$bundle_path.lock" ]]; then
  echo "error: locked parity bundle missing for $name: $bundle_path" >&2
  exit 2
fi

bundler_version="$(awk '/^BUNDLED WITH$/ { getline; gsub(/^[[:space:]]+/, ""); print; exit }' "$bundle_path.lock")"
if [[ -z "$bundler_version" ]]; then
  echo "error: BUNDLED WITH missing from $bundle_path.lock" >&2
  exit 2
fi
if ! gem list --installed --exact bundler --version "$bundler_version" >/dev/null; then
  gem install bundler --version "$bundler_version" --no-document
fi
BUNDLE_GEMFILE="$bundle_path" bundle "_${bundler_version}_" check ||
  BUNDLE_GEMFILE="$bundle_path" bundle "_${bundler_version}_" install --jobs 4 --retry 3

if [[ "$rubocop_extra_args" == "-" ]]; then
  rubocop_extra_args=""
fi

OUT_DIR="$OUT_ROOT/$name" \
RUBOCOP_EXTRA_ARGS="$rubocop_extra_args" \
FAIL_ON_DIFF=1 \
  "$REPO_ROOT/scripts/corpus_parity.sh" \
    "$corpus_dir" "$target_ruby" "$paths" "$bundle_path"
