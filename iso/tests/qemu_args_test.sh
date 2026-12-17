#!/usr/bin/env bash
# Tests for iso/test-qemu.sh: the --print command lines, argument errors and
# the check logic (stub qemu/socat on PATH plus canned serial logs).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
script="$repo/iso/test-qemu.sh"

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
assert_not_contains() {
  if [[ "$3" != *"$2"* ]]; then PASS=$((PASS + 1)); else
    FAIL=$((FAIL + 1)); echo "FAIL: $1"; echo "  expected NOT to contain: $2"; echo "  actual: $3"
  fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
iso="$tmp/fake.iso"
: >"$iso"
export FLUX_QEMU_OUT="$tmp/out"
export FLUX_QEMU_KVM_DEV="$tmp/no-kvm"

# --- --print
rc=0; out="$(bash "$script" --print --case online "$iso" 2>&1)" || rc=$?
assert_eq "print exits 0" 0 "$rc"
for want in virtio-vga "-nic user" /usr/share/edk2/x64/OVMF_CODE.4m.fd /usr/share/edk2/x64/OVMF_VARS.4m.fd \
  readonly=on opt/org.oarpy.flux-iso/test format=raw,if=virtio "-display none" "-machine q35"; do
  assert_contains "online has $want" "$want" "$out"
done
[ -e "$FLUX_QEMU_OUT" ] && { FAIL=$((FAIL + 1)); echo "FAIL: --print must not create work dirs"; } || PASS=$((PASS + 1))

# --- an unwritable output dir fails up front with a hint (iso/out is root-owned after sudo build.sh)
ro="$tmp/ro"; mkdir "$ro"; : >"$tmp/code.fd"; : >"$tmp/vars.fd"; chmod 555 "$ro"
stubq="$tmp/stub-ro"; mkdir "$stubq"
for b in qemu-system-x86_64 socat; do printf '#!/bin/sh\nexit 0\n' >"$stubq/$b"; chmod +x "$stubq/$b"; done
rc=0; out="$(PATH="$stubq:$PATH" FLUX_QEMU_OUT="$ro/qemu" FLUX_QEMU_OVMF_CODE="$tmp/code.fd" FLUX_QEMU_OVMF_VARS="$tmp/vars.fd" \
  bash "$script" --case console "$iso" 2>&1)" || rc=$?
assert_eq "unwritable out exits 1" 1 "$rc"
assert_contains "unwritable out names the dir" "$ro/qemu" "$out"
assert_contains "unwritable out hints chown" "chown" "$out"
assert_not_contains "unwritable out does not boot" "PASS" "$out"
chmod 755 "$ro"

out="$(bash "$script" --print --case offline "$iso" 2>&1)"
assert_contains "offline has -nic none" "-nic none" "$out"
assert_contains "offline has virtio-vga" "virtio-vga" "$out"

out="$(bash "$script" --print --case console "$iso" 2>&1)"
assert_contains "console has -vga none" "-vga none" "$out"
assert_not_contains "console has no virtio-vga" "virtio-vga" "$out"

out="$(bash "$script" --print "$iso" 2>&1)"
assert_contains "all prints online" "virtio-vga" "$out"
assert_contains "all prints console" "-vga none" "$out"

rc=0; out="$(bash "$script" --print --case online "$tmp/missing.iso" 2>&1)" || rc=$?
[ "$rc" -ne 0 ] && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: missing ISO must fail"; }
assert_contains "missing ISO named" "$tmp/missing.iso" "$out"

rc=0; bash "$script" --case bogus "$iso" >/dev/null 2>&1 || rc=$?
assert_eq "bogus case exits 2" 2 "$rc"

# --- check logic with stubs
# Fake OVMF files: the host running the tests may not have edk2-ovmf.
: >"$tmp/code.fd"; : >"$tmp/vars.fd"
export FLUX_QEMU_OVMF_CODE="$tmp/code.fd" FLUX_QEMU_OVMF_VARS="$tmp/vars.fd"
stubs="$tmp/stubs"
mkdir "$stubs"
# qemu: copies the canned serial log for the case into place, then idles.
cat >"$stubs/qemu-system-x86_64" <<'S'
#!/usr/bin/env bash
serial=""; mon=""
for a in "$@"; do
  case "$a" in
    file=*disk.raw*) ;;
    file:*) serial="${a#file:}" ;;
  esac
  case "$a" in unix:*) mon="${a#unix:}"; mon="${mon%%,*}" ;; esac
done
dir="$(dirname "$mon")"
[ -n "${STUB_EXIT_NOW:-}" ] && exit "$STUB_EXIT_NOW"
echo "$$" >"$dir/qemu.pid"
cat "$STUB_SERIAL" >"$serial"
: >"$dir/qemu.alive"
trap 'rm -f "$dir/qemu.alive"; exit 0' TERM
while [ -e "$dir/qemu.alive" ]; do sleep 0.05; done
S
# socat: the monitor. Reads one command from stdin.
cat >"$stubs/socat" <<'S'
#!/usr/bin/env bash
mon="${2#UNIX-CONNECT:}"
dir="$(dirname "$mon")"
read -r cmd
case "$cmd" in
  "screendump "*) cp "$STUB_PPM" "${cmd#screendump }" ;;
  "sendkey ret") [ -n "${STUB_AFTER_KEY:-}" ] && printf '%s\n' "$STUB_AFTER_KEY" >>"$dir/serial.log" ;;
  quit)
    [ -n "${STUB_WRITE_DISK:-}" ] && printf 'x' | dd of="$dir/disk.raw" conv=notrunc status=none
    rm -f "$dir/qemu.alive" ;;
esac
exit 0
S
chmod +x "$stubs"/*

mkppm() { # name colour-hex-triplet-as-"r g b" count
  python3 -I - "$1" "$2" "$3" <<'PY'
import sys
name, rgb, n = sys.argv[1], [int(x) for x in sys.argv[2].split(",")], int(sys.argv[3])
w, h = 100, 100
px = bytearray()
for i in range(w * h):
    px += bytes(rgb) if i < n else bytes((0, 0, 0))
open(name, "wb").write(b"P6\n%d %d\n255\n" % (w, h) + bytes(px))
PY
}
mkppm "$tmp/good.ppm" 34,211,238 500
mkppm "$tmp/black.ppm" 0,0,0 0
mkppm "$tmp/violet.ppm" 139,92,246 300

PRE="FLUX-ISO-TEST"
printf '%s session=cage\r\n%s ready\r\n%s screen=welcome\r\n' $PRE $PRE $PRE >"$tmp/online.log"
printf '%s session=cage\n%s screen=welcome\n' $PRE $PRE >"$tmp/offline.log"
printf '%s session=console\n%s ready\n%s screen=welcome\n' $PRE $PRE $PRE >"$tmp/console.log"
printf 'boot noise only\n' >"$tmp/empty.log"

run() { # case log ppm after-key [extra env...]
  local c="$1" log="$2" ppm="$3" after="$4"
  shift 4
  rm -rf "$FLUX_QEMU_OUT"
  env PATH="$stubs:$PATH" STUB_SERIAL="$log" STUB_PPM="$ppm" STUB_AFTER_KEY="$after" \
    FLUX_QEMU_POLL=0.05 FLUX_QEMU_HOST_ONLINE=1 "$@" \
    bash "$script" --case "$c" --timeout 3 "$iso" 2>&1
}

rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "$PRE screen=step-distro")" || rc=$?
assert_eq "online pass rc" 0 "$rc"
assert_contains "online PASS line" "PASS online" "$out"

rc=0; out="$(run online "$tmp/online.log" "$tmp/violet.ppm" "$PRE screen=step-distro")" || rc=$?
assert_eq "violet screenshot passes" 0 "$rc"

rc=0; out="$(run online "$tmp/online.log" "$tmp/black.ppm" "$PRE screen=step-distro")" || rc=$?
assert_eq "black screenshot fails" 1 "$rc"
assert_contains "black FAIL reason" "FAIL online" "$out"

rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "")" || rc=$?
assert_eq "no step-distro fails" 1 "$rc"
assert_contains "step-distro named" "screen=step-distro" "$out"

rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "$PRE screen=step-distro" STUB_WRITE_DISK=1)" || rc=$?
assert_eq "written disk fails" 1 "$rc"
assert_contains "disk reason" "disk" "$out"

rc=0; out="$(run online "$tmp/empty.log" "$tmp/good.ppm" "")" || rc=$?
assert_eq "missing markers fail" 1 "$rc"
assert_contains "serial tail shown" "boot noise only" "$out"

rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "$PRE screen=step-distro" FLUX_QEMU_HOST_ONLINE=0)" || rc=$?
assert_eq "offline host fails online case" 1 "$rc"
assert_contains "host offline reason" "online" "$out"

rc=0; out="$(run offline "$tmp/offline.log" "$tmp/black.ppm" "$PRE screen=network")" || rc=$?
assert_eq "offline case pass" 0 "$rc"
assert_contains "offline PASS" "PASS offline" "$out"

rc=0; out="$(run console "$tmp/console.log" "$tmp/black.ppm" "")" || rc=$?
assert_eq "console case pass" 0 "$rc"

rc=0; out="$(run all "$tmp/online.log" "$tmp/good.ppm" "$PRE screen=step-distro")" || rc=$?
assert_eq "all with online log: offline/console fail" 1 "$rc"
assert_contains "all reports PASS online" "PASS online" "$out"

# --- preflight and early exit
rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "" FLUX_QEMU_BIN=no-such-qemu 2>&1)" || rc=$?
[ "$rc" -ne 0 ] && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: missing qemu must fail"; }
assert_contains "missing qemu named" "no-such-qemu" "$out"
rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "" FLUX_QEMU_OVMF_VARS="$tmp/nope.fd")" || rc=$?
[ "$rc" -ne 0 ] && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: missing OVMF vars must fail"; }
assert_contains "missing vars named" "$tmp/nope.fd" "$out"
rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "" FLUX_QEMU_OVMF_CODE="$tmp/nope2.fd")" || rc=$?
[ "$rc" -ne 0 ] && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: missing OVMF code must fail"; }
assert_contains "missing code named" "$tmp/nope2.fd" "$out"

start=$SECONDS
rc=0; out="$(run online "$tmp/online.log" "$tmp/good.ppm" "" STUB_EXIT_NOW=3 2>&1)" || rc=$?
assert_eq "early exit fails" 1 "$rc"
assert_contains "early exit reason" "qemu exited early (status 3)" "$out"
[ $((SECONDS - start)) -lt 3 ] && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: early exit must not wait the timeout"; }

# --- TERM mid-run leaves no QEMU behind
rm -rf "$FLUX_QEMU_OUT"
env PATH="$stubs:$PATH" STUB_SERIAL="$tmp/empty.log" STUB_PPM="$tmp/good.ppm" \
  FLUX_QEMU_POLL=0.05 FLUX_QEMU_HOST_ONLINE=1 \
  bash "$script" --case console --timeout 30 "$iso" >/dev/null 2>&1 &
spid=$!
for _ in $(seq 100); do [ -s "$FLUX_QEMU_OUT/console/qemu.pid" ] && break; sleep 0.05; done
qpid="$(cat "$FLUX_QEMU_OUT/console/qemu.pid" 2>/dev/null || true)"
kill -0 "$qpid" 2>/dev/null && PASS=$((PASS + 1)) || { FAIL=$((FAIL + 1)); echo "FAIL: stub qemu should be running"; }
kill -TERM "$spid"
wait "$spid" 2>/dev/null || true
sleep 0.2
if kill -0 "$qpid" 2>/dev/null; then FAIL=$((FAIL + 1)); echo "FAIL: qemu survived TERM"; kill -9 "$qpid"; else PASS=$((PASS + 1)); fi

echo "qemu_args_test: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
