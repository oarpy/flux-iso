#!/usr/bin/env bash
# Tests for iso/build.sh --prepare-only against a fake releng tree.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
build="$repo/iso/build.sh"
fix="$here/fixtures"

PASS=0
FAIL=0
assert_eq() {
  if [ "$2" = "$3" ]; then PASS=$((PASS + 1)); else
    FAIL=$((FAIL + 1)); echo "FAIL: $1"; echo "  expected: $2"; echo "  actual:   $3"
  fi
}
assert_contains() {
  if [[ "$3" == *"$2"* ]]; then PASS=$((PASS + 1)); else
    FAIL=$((FAIL + 1)); echo "FAIL: $1"; echo "  expected to contain: $2"; echo "  actual: $3"
  fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# Fake binary and firstboot stand-ins.
printf '#!/bin/sh\necho "flux-iso 0.1.0"\n' >"$tmp/flux-iso"
chmod +x "$tmp/flux-iso"
mkdir "$tmp/firstboot"
echo '#!/usr/bin/env bash' >"$tmp/firstboot/flux-firstboot"
echo '[Unit]' >"$tmp/firstboot/flux-firstboot.service"

# Fake Flux repo with two commits.
fx="$tmp/flux-src"
mkdir -p "$fx/install"
g() { git -C "$fx" -c user.name=t -c user.email=t@t "$@"; }
git init -q "$fx"
echo one >"$fx/README"
g add . && g commit -q -m first
printf '#!/bin/sh\n' >"$fx/install/install.sh"
chmod +x "$fx/install/install.sh"
g add . && g commit -q -m second
second="$(g rev-parse HEAD)"

run() { # run <name> args... ; sets rc, err
  local w="$tmp/work-$1"; shift
  set +e
  err="$(bash "$build" --prepare-only --releng "$fix/releng" --binary "$tmp/flux-iso" \
    --firstboot "$tmp/firstboot" --flux-src "$fx" --work "$w" "$@" 2>&1 >/dev/null)"
  rc=$?
  set -e
}

assert_eq "flux-commit pinned" "1368265c3ab28c181d396af8d9b17842a3968b4c" "$(cat "$repo/iso/flux-commit")"

# Happy path.
run happy --flux-commit "$second"
assert_eq "happy exit" 0 "$rc"
p="$tmp/work-happy/profile"
assert_eq "iwd once" 1 "$(grep -cx iwd "$p/packages.x86_64")"
for pkg in cage foot ttf-iosevka-nerd terminus-font pciutils base; do
  assert_eq "pkg $pkg" 1 "$(grep -cx "$pkg" "$p/packages.x86_64")"
done
assert_eq "iso_name" flux-iso "$(bash -c "cd '$p'; source profiledef.sh; echo \$iso_name")"
perms="$(bash -c "cd '$p'; source profiledef.sh; for k in \"\${!file_permissions[@]}\"; do echo \"\$k=\${file_permissions[\$k]}\"; done")"
assert_contains "perm binary" "/usr/local/bin/flux-iso=0:0:755" "$perms"
assert_contains "perm install.sh" "/usr/share/flux-iso/flux/install/install.sh=0:0:755" "$perms"
assert_contains "perm shadow" "/etc/shadow=0:0:400" "$perms"
case "$perms" in *"flux/README"*) assert_eq "README not listed" no yes ;; *) PASS=$((PASS + 1)) ;; esac
assert_eq "binary copied" yes "$([ -x "$p/airootfs/usr/local/bin/flux-iso" ] && echo yes || echo no)"
assert_eq "firstboot copied" yes "$([ -f "$p/airootfs/usr/share/flux-iso/firstboot/flux-firstboot.service" ] && echo yes || echo no)"
c="$p/airootfs/usr/share/flux-iso/flux"
assert_eq "clone HEAD" "$second" "$(git -C "$c" rev-parse HEAD)"
assert_eq "origin url" https://github.com/oarpy/flux.git "$(git -C "$c" remote get-url origin)"
assert_eq "has .git" yes "$([ -d "$c/.git" ] && echo yes || echo no)"
assert_eq "worktree checked out" yes "$([ -f "$c/README" ] && echo yes || echo no)"

# Overlay .append.
run append --flux-commit "$second" --overlay "$fix/overlay-append"
assert_eq "append exit" 0 "$rc"
# shellcheck disable=SC2088 # the literal ~ is what releng's .zlogin holds
assert_eq ".zlogin appended" "$(printf '%s\n%s' '~/.automated_script.sh' 'echo appended')" "$(cat "$tmp/work-append/profile/airootfs/root/.zlogin")"
assert_eq "no .append left" no "$([ -e "$tmp/work-append/profile/airootfs/root/.zlogin.append" ] && echo yes || echo no)"

# Unknown commit.
missing=0123456789abcdef0123456789abcdef01234567
run nocommit --flux-commit "$missing"
assert_eq "unknown commit exit" 1 "$rc"
assert_contains "unknown commit named" "$missing" "$err"

# Bad commit syntax: fails before cloning.
run badsha --flux-commit abc
assert_eq "bad sha exit" 1 "$rc"
assert_eq "bad sha: no clone" no "$([ -e "$tmp/work-badsha/profile" ] && echo yes || echo no)"

# Missing binary.
set +e
err="$(bash "$build" --prepare-only --releng "$fix/releng" --binary "$tmp/nope" --firstboot "$tmp/firstboot" \
  --flux-src "$fx" --flux-commit "$second" --work "$tmp/work-nobin" 2>&1 >/dev/null)"
rc=$?
set -e
assert_eq "missing binary exit" 1 "$rc"
assert_contains "missing binary hint" "cargo build --release" "$err"

# Non-root without --prepare-only.
if [ "$(id -u)" -ne 0 ]; then
  set +e
  err="$(bash "$build" --releng "$fix/releng" --binary "$tmp/flux-iso" --firstboot "$tmp/firstboot" \
    --flux-src "$fx" --flux-commit "$second" --work "$tmp/work-root" 2>&1 >/dev/null)"
  rc=$?
  set -e
  assert_eq "non-root exit" 1 "$rc"
  assert_contains "non-root msg" "needs root" "$err"
  assert_eq "non-root: no work dir" no "$([ -e "$tmp/work-root" ] && echo yes || echo no)"
fi

# Unknown flag.
set +e
bash "$build" --bogus >/dev/null 2>&1
rc=$?
set -e
assert_eq "unknown flag exit" 2 "$rc"

# Dangerous work dirs: refused before any rm.
for bad in "" / "relative/dir"; do
  set +e
  err="$(bash "$build" --prepare-only --releng "$fix/releng" --binary "$tmp/flux-iso" --firstboot "$tmp/firstboot" \
    --flux-src "$fx" --flux-commit "$second" --work "$bad" 2>&1 >/dev/null)"
  rc=$?
  set -e
  assert_eq "bad work '$bad' exit" 1 "$rc"
  assert_contains "bad work '$bad' msg" "--work" "$err"
done

# kbd shipped.
assert_eq "pkg kbd" 1 "$(grep -cx kbd "$p/packages.x86_64")"

# Stale mkarchiso state is removed before mkarchiso runs (stubbed id/mkarchiso).
stub="$tmp/stub"; mkdir "$stub"
printf '#!/bin/sh\n[ "$1" = -u ] && echo 0 || /usr/bin/id "$@"\n' >"$stub/id"
cat >"$stub/mkarchiso" <<S
#!/usr/bin/env bash
[ -e "$tmp/work-mk/mkarchiso/stale" ] && echo present >"$tmp/mk-saw" || echo clean >"$tmp/mk-saw"
out=""; while [ \$# -gt 0 ]; do [ "\$1" = -o ] && out=\$2; shift; done
touch "\$out/x.iso"
S
chmod +x "$stub/id" "$stub/mkarchiso"
mkdir -p "$tmp/work-mk/mkarchiso"; touch "$tmp/work-mk/mkarchiso/stale"
PATH="$stub:$PATH" bash "$build" --releng "$fix/releng" --binary "$tmp/flux-iso" --firstboot "$tmp/firstboot" \
  --flux-src "$fx" --flux-commit "$second" --work "$tmp/work-mk" --out "$tmp/out-mk" >/dev/null 2>&1 || true
assert_eq "mkarchiso state cleaned" clean "$(cat "$tmp/mk-saw" 2>/dev/null || echo none)"

# Under sudo, the ISO, its checksum and the out dir go back to the invoking user.
printf '#!/bin/sh\necho "$*" >>"%s/chown-calls"\n' "$tmp" >"$stub/chown"; chmod +x "$stub/chown"
rm -rf "$tmp/out-mk"
SUDO_UID=4242 SUDO_GID=4343 PATH="$stub:$PATH" bash "$build" --releng "$fix/releng" --binary "$tmp/flux-iso" --firstboot "$tmp/firstboot" \
  --flux-src "$fx" --flux-commit "$second" --work "$tmp/work-mk" --out "$tmp/out-mk" >/dev/null 2>&1 || true
calls="$(cat "$tmp/chown-calls" 2>/dev/null || true)"
assert_contains "chown to sudo user" "4242:4343 $tmp/out-mk $tmp/out-mk/x.iso $tmp/out-mk/x.iso.sha256" "$calls"
assert_eq "chown not recursive" 0 "$(grep -c -- -R <<<"$calls" || true)"

echo "build_test: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
