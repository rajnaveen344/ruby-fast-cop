#!/usr/bin/env bash
# Regenerate or verify src/cop_defaults.rs from the locked RuboCop 1.85 bundle.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export BUNDLE_GEMFILE="${BUNDLE_GEMFILE:-$REPO_ROOT/scripts/parity_bundles/sidekiq.gemfile}"

exec bundle exec ruby "$REPO_ROOT/scripts/regenerate_cop_defaults.rb" "$@"
