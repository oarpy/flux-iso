#!/usr/bin/env bash
# Syntax-check (and shellcheck, when installed) every shell script, then run
# every *_test.sh under iso/tests and firstboot/tests.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo"

scripts=()
add() { local f; for f in "$@"; do [ -f "$f" ] && scripts+=("$f"); done; return 0; }
add iso/build.sh iso/test-qemu.sh scripts/*.sh iso/profile/airootfs/usr/local/bin/* \
  firstboot/flux-firstboot iso/tests/*.sh firstboot/tests/*.sh

failed=0
for s in "${scripts[@]}"; do
  if bash -n "$s"; then echo "syntax ok: $s"; else echo "SYNTAX ERROR: $s"; failed=$((failed + 1)); fi
done

if command -v shellcheck >/dev/null 2>&1; then
  for s in "${scripts[@]}"; do
    if shellcheck -S warning "$s"; then :; else echo "SHELLCHECK: $s"; failed=$((failed + 1)); fi
  done
fi

tests=()
for t in iso/tests/*_test.sh firstboot/tests/*_test.sh; do [ -f "$t" ] && tests+=("$t"); done
for t in "${tests[@]}"; do
  echo "== $t"
  if bash "$t"; then :; else failed=$((failed + 1)); fi
done

echo "test-shell: ${#scripts[@]} scripts, ${#tests[@]} test files, $failed failure(s)"
[ "$failed" -eq 0 ]
