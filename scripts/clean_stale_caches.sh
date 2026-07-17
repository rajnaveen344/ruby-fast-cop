#!/usr/bin/env bash
# Remove stale cache directories created by ruby-fast-cop parity tooling.
# Corpus checkouts and parity result files are never removed.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP_ROOT="$(cd /tmp && pwd -P)"
DAYS="${STALE_CACHE_DAYS:-7}"
DRY_RUN=0
QUIET=0

usage() {
  cat <<'EOF'
Usage: scripts/clean_stale_caches.sh [--days N] [--dry-run] [--quiet]

Removes stale directories named rubocop_cache beneath:
  scripts/parity_results/
  /tmp/ruby-fast-cop-*/

Corpus checkouts, parity artifacts, Cargo outputs, and gem caches are preserved.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --days)
      [[ $# -ge 2 ]] || { echo "error: --days requires a value" >&2; exit 2; }
      DAYS="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --quiet)
      QUIET=1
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

[[ "$DAYS" =~ ^[0-9]+$ ]] || { echo "error: --days must be a nonnegative integer" >&2; exit 2; }

removed=0
reclaimed_kib=0

remove_cache() {
  local cache_dir="$1"
  local size_kib

  # Directory mtimes can remain old while a cache file is active.
  if find "$cache_dir" -type f -mtime "-$DAYS" -print -quit 2>/dev/null | grep -q .; then
    return
  fi

  size_kib="$(du -sk "$cache_dir" 2>/dev/null | awk '{print $1+0}')"
  if [[ "$DRY_RUN" -eq 1 ]]; then
    [[ "$QUIET" -eq 1 ]] || echo "would remove: $cache_dir (${size_kib} KiB)"
  else
    find "$cache_dir" -depth -delete
    [[ "$QUIET" -eq 1 ]] || echo "removed: $cache_dir (${size_kib} KiB)"
  fi
  removed=$((removed + 1))
  reclaimed_kib=$((reclaimed_kib + size_kib))
}

if [[ -d "$REPO_ROOT/scripts/parity_results" ]]; then
  while IFS= read -r -d '' cache_dir; do
    remove_cache "$cache_dir"
  done < <(
    find "$REPO_ROOT/scripts/parity_results" -type d -name rubocop_cache \
      -mtime "+$DAYS" -prune -print0 2>/dev/null
  )
fi

while IFS= read -r -d '' cache_dir; do
  if [[ "$cache_dir" == "$TMP_ROOT"/ruby-fast-cop-*/rubocop_cache ||
        "$cache_dir" == "$TMP_ROOT"/ruby-fast-cop-*/*/rubocop_cache ]]; then
    remove_cache "$cache_dir"
  fi
done < <(
  find "$TMP_ROOT" -maxdepth 4 -type d -name rubocop_cache \
    -mtime "+$DAYS" -prune -print0 2>/dev/null
)

if [[ "$QUIET" -ne 1 ]]; then
  action="removed"
  [[ "$DRY_RUN" -eq 1 ]] && action="would remove"
  echo "cache cleanup: $action $removed directorie(s), ${reclaimed_kib} KiB"
fi
