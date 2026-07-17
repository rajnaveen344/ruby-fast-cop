#!/usr/bin/env bash
# Regenerates src/cop_defaults.rs from RuboCop's config/default.yml.
#
# Run when the bundled RuboCop version changes. Source of truth is the
# Enabled: false / Enabled: pending markers on each cop section in
# /tmp/rubocop-repo/config/default.yml.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEFAULT_YML="${RUBOCOP_DEFAULT_YML:-/tmp/rubocop-repo/config/default.yml}"
OUT="$REPO_ROOT/src/cop_defaults.rs"

if [[ ! -f "$DEFAULT_YML" ]]; then
  echo "error: $DEFAULT_YML not found (clone rubocop into /tmp/rubocop-repo first)" >&2
  exit 1
fi

VERSION="${RUBOCOP_VERSION:-$(grep -m1 '^# version:' "$DEFAULT_YML" 2>/dev/null | sed 's/^# version: *//' || true)}"
[[ -z "$VERSION" ]] && VERSION="(unknown)"

DISABLED_TMP="$(mktemp)"
PENDING_TMP="$(mktemp)"
UNSAFE_AUTOCORRECT_TMP="$(mktemp)"
UNSAFE_TMP="$(mktemp)"
trap 'rm -f "$DISABLED_TMP" "$PENDING_TMP" "$UNSAFE_AUTOCORRECT_TMP" "$UNSAFE_TMP"' EXIT

awk '/^[A-Z][a-zA-Z]+\/[A-Z][a-zA-Z]+:$/ { cop = $1; sub(/:$/, "", cop) }
     /^  Enabled: false$/ { print cop }' "$DEFAULT_YML" | sort -u > "$DISABLED_TMP"
awk '/^[A-Z][a-zA-Z]+\/[A-Z][a-zA-Z]+:$/ { cop = $1; sub(/:$/, "", cop) }
     /^  Enabled: pending$/ { print cop }' "$DEFAULT_YML" | sort -u > "$PENDING_TMP"
awk '/^[A-Z][a-zA-Z]+\/[A-Z][a-zA-Z]+:$/ { cop = $1; sub(/:$/, "", cop) }
     /^  SafeAutoCorrect: false$/ { print cop }' "$DEFAULT_YML" | sort -u > "$UNSAFE_AUTOCORRECT_TMP"
awk '/^[A-Z][a-zA-Z]+\/[A-Z][a-zA-Z]+:$/ { cop = $1; sub(/:$/, "", cop) }
     /^  Safe: false$/ { print cop }' "$DEFAULT_YML" | sort -u > "$UNSAFE_TMP"

{
  echo "//! Auto-generated default-enablement tables for RuboCop cops."
  echo "//!"
  echo "//! Source: RuboCop $VERSION \`config/default.yml\`."
  echo "//! Cops not in either list are enabled by default."
  echo "//!"
  echo "//! Regenerate with \`scripts/regenerate_cop_defaults.sh\`."
  echo ""
  echo "/// Cops marked \`Enabled: false\` in RuboCop's default.yml."
  echo "pub const DISABLED_BY_DEFAULT: &[&str] = &["
  awk '{ printf "    \"%s\",\n", $1 }' "$DISABLED_TMP"
  echo "];"
  echo ""
  echo "/// Cops marked \`Enabled: pending\` in RuboCop's default.yml."
  echo "/// These run only when \`AllCops.NewCops: enable\` is set."
  echo "pub const PENDING_BY_DEFAULT: &[&str] = &["
  awk '{ printf "    \"%s\",\n", $1 }' "$PENDING_TMP"
  echo "];"
  echo ""
  echo "/// Cops marked \`SafeAutoCorrect: false\` in RuboCop's default.yml."
  echo "/// Their corrections run with \`-A\`, but not safe \`-a\`."
  echo "pub const UNSAFE_AUTOCORRECT: &[&str] = &["
  awk '{ printf "    \"%s\",\n", $1 }' "$UNSAFE_AUTOCORRECT_TMP"
  echo "];"
  echo ""
  echo "/// Cops marked \`Safe: false\` in RuboCop's default.yml."
  echo "/// Their corrections run with \`-A\`, but not safe \`-a\`."
  echo "pub const UNSAFE: &[&str] = &["
  awk '{ printf "    \"%s\",\n", $1 }' "$UNSAFE_TMP"
  echo "];"
} > "$OUT"

echo "Wrote $OUT"
echo "  disabled-by-default: $(wc -l < "$DISABLED_TMP" | tr -d ' ')"
echo "  pending-by-default:  $(wc -l < "$PENDING_TMP" | tr -d ' ')"
echo "  unsafe-autocorrect:   $(wc -l < "$UNSAFE_AUTOCORRECT_TMP" | tr -d ' ')"
echo "  unsafe:               $(wc -l < "$UNSAFE_TMP" | tr -d ' ')"
