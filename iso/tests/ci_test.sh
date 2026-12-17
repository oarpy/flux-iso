#!/usr/bin/env bash
# Grep-level checks on .github/workflows/iso.yml (no YAML parser needed).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
wf="$repo/.github/workflows/iso.yml"

PASS=0
FAIL=0
check() { # label, grep -E pattern
  if [ -f "$wf" ] && grep -Eq -- "$2" "$wf"; then PASS=$((PASS + 1)); else
    FAIL=$((FAIL + 1)); echo "FAIL: $1 (missing: $2)"
  fi
}
check_absent() {
  if [ ! -f "$wf" ] || ! grep -Eq -- "$2" "$wf"; then PASS=$((PASS + 1)); else
    FAIL=$((FAIL + 1)); echo "FAIL: $1 (found: $2)"
  fi
}

if [ -f "$wf" ]; then PASS=$((PASS + 1)); else FAIL=$((FAIL + 1)); echo "FAIL: workflow exists"; fi
check "arch container" 'archlinux:latest'
check "privileged" '--privileged'
check "release build" 'cargo build --release --locked'
check "build script" '\./iso/build\.sh'
check "shell tests" 'scripts/test-shell\.sh'
check "tag trigger" "tags:"
check "v* tags" "'v\\*'"
check "write perm" 'contents: write'
check "gh release" 'gh release create'
check "sha256" '\.sha256'
check "python in test job" '--needed git rust shellcheck python'
check_absent "no sudo" '\bsudo\b'
if [ -f "$wf" ]; then
  bad="$(grep -E '^[[:space:]-]*uses:' "$wf" | grep -Ev 'uses:[[:space:]]*actions/' || true)"
  if [ -z "$bad" ]; then PASS=$((PASS + 1)); else FAIL=$((FAIL + 1)); echo "FAIL: non-actions/* uses: $bad"; fi
fi

echo "ci_test: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
