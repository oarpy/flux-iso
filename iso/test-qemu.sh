#!/usr/bin/env bash
# Boot the ISO headless in QEMU + OVMF with the fw_cfg test flag and check the
# installer comes up (serial markers, a screendump) without touching the disk.
# Usage: iso/test-qemu.sh [--case online|offline|console|all] [--timeout SECS] [--print] [ISO]
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OVMF_CODE="${FLUX_QEMU_OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.4m.fd}"
OVMF_VARS="${FLUX_QEMU_OVMF_VARS:-/usr/share/edk2/x64/OVMF_VARS.4m.fd}"
OUT="${FLUX_QEMU_OUT:-$here/out/qemu}"
QEMU_BIN="${FLUX_QEMU_BIN:-qemu-system-x86_64}"
KVM_DEV="${FLUX_QEMU_KVM_DEV:-/dev/kvm}"
POLL="${FLUX_QEMU_POLL:-1}"
PREFIX="FLUX-ISO-TEST"

usage() {
  echo "usage: ${0##*/} [--case online|offline|console|all] [--timeout SECS] [--print] [ISO]" >&2
}

case_sel=all
timeout_s=240
print_only=0
iso=""
while [ $# -gt 0 ]; do
  case "$1" in
    --case) [ $# -ge 2 ] || { usage; exit 2; }; case_sel="$2"; shift 2 ;;
    --timeout) [ $# -ge 2 ] || { usage; exit 2; }; timeout_s="$2"; shift 2 ;;
    --print) print_only=1; shift ;;
    -h | --help) usage; exit 0 ;;
    -*) echo "unknown option: $1" >&2; usage; exit 2 ;;
    *) iso="$1"; shift ;;
  esac
done
case "$case_sel" in
  online | offline | console) cases=("$case_sel") ;;
  all) cases=(online offline console) ;;
  *) echo "unknown case: $case_sel" >&2; usage; exit 2 ;;
esac
[[ "$timeout_s" =~ ^[0-9]+$ ]] || { echo "bad --timeout: $timeout_s" >&2; exit 2; }

if [ -z "$iso" ]; then
  # shellcheck disable=SC2012
  iso="$(ls -t "$here"/out/flux-iso-*.iso 2>/dev/null | head -n1 || true)"
  [ -n "$iso" ] || { echo "no ISO given and none found in $here/out/" >&2; exit 1; }
fi
[ -f "$iso" ] || { echo "ISO not found: $iso" >&2; exit 1; }
iso="$(readlink -f -- "$iso")"

qemu_cmd() { # case dir -> prints argv, one word per line
  local c="$1" dir="$2"
  local -a a=("$QEMU_BIN" -machine q35 -m 4096 -smp 2)
  if [ -w "$KVM_DEV" ]; then a+=(-accel kvm -cpu host); else a+=(-accel tcg -cpu max); fi
  a+=(
    -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE"
    -drive "if=pflash,format=raw,file=$dir/vars.fd"
    -drive "file=$dir/disk.raw,format=raw,if=virtio"
    -drive "file=$iso,media=cdrom,readonly=on"
    -display none
    -serial "file:$dir/serial.log"
    -monitor "unix:$dir/mon.sock,server,nowait"
    -fw_cfg "name=opt/org.oarpy.flux-iso/test,string=1"
  )
  case "$c" in
    online) a+=(-device virtio-vga -nic "user,model=virtio-net-pci") ;;
    offline) a+=(-device virtio-vga -nic none) ;;
    console) a+=(-vga none -nic "user,model=virtio-net-pci") ;;
  esac
  printf '%s\n' "${a[@]}"
}

if [ "$print_only" -eq 1 ]; then
  for c in "${cases[@]}"; do
    mapfile -t words < <(qemu_cmd "$c" "$OUT/$c")
    echo "$c: cp $OVMF_VARS $OUT/$c/vars.fd; truncate -s 32G $OUT/$c/disk.raw"
    echo "$c: ${words[*]}"
  done
  exit 0
fi

command -v "$QEMU_BIN" >/dev/null || { echo "$QEMU_BIN not found on PATH" >&2; exit 1; }
[ -f "$OVMF_CODE" ] || { echo "OVMF code file not found: $OVMF_CODE" >&2; exit 1; }
[ -f "$OVMF_VARS" ] || { echo "OVMF vars file not found: $OVMF_VARS" >&2; exit 1; }
command -v socat >/dev/null || { echo "socat is required" >&2; exit 1; }
command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 1; }
if ! mkdir -p "$OUT" 2>/dev/null || [ ! -w "$OUT" ]; then
  echo "cannot write to $OUT (iso/out is owned by root after an older sudo build.sh?)" >&2
  echo "fix: sudo chown -R \"\$USER:\" \"$(dirname "$OUT")\"  or set FLUX_QEMU_OUT to a writable dir" >&2
  exit 1
fi
[ -w "$KVM_DEV" ] || echo "WARNING: $KVM_DEV is not writable, using TCG (slow); consider a larger --timeout" >&2

host_online() {
  if [ -n "${FLUX_QEMU_HOST_ONLINE:-}" ]; then [ "$FLUX_QEMU_HOST_ONLINE" = 1 ]; return; fi
  [ -n "$(ip route show default 2>/dev/null || true)" ]
}

# Always stop QEMU on exit or on a signal: TERM, wait at most 5 s, then KILL.
QPID=""
stop_qemu() {
  [ -n "$QPID" ] || return 0
  local i=0 p="$QPID"
  QPID=""
  kill "$p" 2>/dev/null || true
  while kill -0 "$p" 2>/dev/null && [ "$i" -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
  if kill -0 "$p" 2>/dev/null; then kill -9 "$p" 2>/dev/null || true; fi
  wait "$p" 2>/dev/null || true
}
trap stop_qemu EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# qemu_alive: true while QEMU runs; otherwise sets failure and returns 1.
qemu_alive() {
  [ -n "$QPID" ] || return 0
  kill -0 "$QPID" 2>/dev/null && return 0
  local st=0
  wait "$QPID" 2>/dev/null || st=$?
  failure="qemu exited early (status $st)"
  QPID=""
  return 1
}

monitor() { printf '%s\n' "$1" | socat - "UNIX-CONNECT:$dir/mon.sock" >/dev/null 2>&1 || true; }

# wait_marker <text>: poll serial.log for a whole marker line until the deadline.
wait_marker() {
  local want="$1" end=$((SECONDS + timeout_s))
  while :; do
    if grep -Fxq "$PREFIX $want" < <(tr -d '\r' <"$dir/serial.log" 2>/dev/null); then return 0; fi
    qemu_alive || return 1
    if [ "$SECONDS" -ge "$end" ]; then
      failure="missing serial marker '$want' after ${timeout_s}s"
      return 1
    fi
    sleep "$POLL"
  done
}

# >= 200 pixels within RGB distance 40 of cyan or violet.
check_pixels() {
  python3 -I - "$1" <<'PY'
import sys
d = open(sys.argv[1], "rb").read()
pos = 0
tok = []
while len(tok) < 4:
    while d[pos:pos + 1].isspace():
        pos += 1
    if d[pos:pos + 1] == b"#":
        while d[pos:pos + 1] != b"\n":
            pos += 1
        continue
    s = pos
    while not d[pos:pos + 1].isspace():
        pos += 1
    tok.append(d[s:pos])
pos += 1
if tok[0] != b"P6":
    sys.exit(1)
w, h = int(tok[1]), int(tok[2])
px = d[pos:pos + w * h * 3]
targets = [(34, 211, 238), (139, 92, 246)]
n = 0
for i in range(0, len(px) - 2, 3):
    r, g, b = px[i], px[i + 1], px[i + 2]
    for t in targets:
        if (r - t[0]) ** 2 + (g - t[1]) ** 2 + (b - t[2]) ** 2 <= 1600:
            n += 1
            break
sys.exit(0 if n >= 200 else 1)
PY
}

screenshot_check() {
  local shot="$dir/shot.ppm" end=$((SECONDS + 30))
  rm -f "$shot"
  monitor "screendump $shot"
  while [ ! -s "$shot" ]; do
    qemu_alive || return 1
    if [ "$SECONDS" -ge "$end" ]; then failure="screendump produced no file"; return 1; fi
    sleep "$POLL"
  done
  sleep "$POLL"
  if ! check_pixels "$shot"; then
    failure="screendump has fewer than 200 cyan/violet pixels (no UI drawn?)"
    return 1
  fi
}

run_case() {
  local c="$1"
  dir="$OUT/$c"
  failure=""
  rm -rf "$dir"
  mkdir -p "$dir"
  : >"$dir/serial.log"
  truncate -s 32G "$dir/disk.raw"
  cp "$OVMF_VARS" "$dir/vars.fd"

  if [ "$c" = online ] && ! host_online; then
    failure="the online case needs the host online (no default route)"
  fi

  QPID=""
  if [ -z "$failure" ]; then
    mapfile -t words < <(qemu_cmd "$c" "$dir")
    "${words[@]}" >"$dir/qemu.out" 2>&1 &
    QPID=$!
    {
      case "$c" in
        online)
          wait_marker session=cage && wait_marker ready && wait_marker screen=welcome \
            && screenshot_check && { monitor "sendkey ret"; wait_marker screen=step-distro; }
          ;;
        offline)
          wait_marker session=cage && wait_marker screen=welcome \
            && { monitor "sendkey ret"; wait_marker screen=network; }
          ;;
        console)
          wait_marker session=console && wait_marker ready && wait_marker screen=welcome
          ;;
      esac
    } || true
  fi

  if [ -n "$QPID" ]; then
    monitor quit
    local end=$((SECONDS + 15))
    while kill -0 "$QPID" 2>/dev/null && [ "$SECONDS" -lt "$end" ]; do sleep "$POLL"; done
    stop_qemu
  fi
  # The blank disk must never be written: no allocated blocks.
  if [ -z "$failure" ] && [ "$(stat -c %b "$dir/disk.raw")" != 0 ]; then
    failure="the blank disk was written to (disk.raw has allocated blocks)"
  fi

  if [ -z "$failure" ]; then
    echo "PASS $c"
    return 0
  fi
  echo "FAIL $c: $failure"
  echo "--- last 20 serial lines ($dir/serial.log)"
  tail -n 20 "$dir/serial.log" 2>/dev/null || true
  return 1
}

rc=0
for c in "${cases[@]}"; do
  run_case "$c" || rc=1
done
exit "$rc"
