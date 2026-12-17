#!/usr/bin/env bash
# Tests for flux-iso-session against a fake root and stub commands.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
session="$repo/iso/profile/airootfs/usr/local/bin/flux-iso-session"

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

stubs="$tmp/stubs"
mkdir "$stubs"
cat >"$stubs/cage" <<'S'
#!/usr/bin/env bash
echo "cage $*" >>"$CALLS"
[ -n "${CAGE_BROKEN:-}" ] && exit 1
[ -n "${CAGE_HANG:-}" ] && exec sleep 300
while [ "$1" != "--" ]; do shift; done; shift
exec "$@"
S
cat >"$stubs/foot" <<'S'
#!/usr/bin/env bash
echo "foot $*" >>"$CALLS"
while [ "$1" != "--" ]; do shift; done; shift
exec "$@"
S
cat >"$stubs/flux-iso" <<'S'
#!/usr/bin/env bash
[ -z "${FAKE_ERR:-}" ] || echo "$FAKE_ERR" >&2
echo "flux-iso $*|TERM=${TERM:-}|XKB=${XKB_DEFAULT_LAYOUT:-}|EVIL=${EVIL:-}" >>"$CALLS"
mkdir -p "$FLUX_ISO_ROOT/run/flux-iso"
: >"$FLUX_ISO_ROOT/run/flux-iso/ready"
echo welcome >"$FLUX_ISO_ROOT/run/flux-iso/screen"
code=0
if [ -s "$QUEUE" ]; then
  code="$(head -n1 "$QUEUE")"
  tail -n +2 "$QUEUE" >"$QUEUE.n" && mv "$QUEUE.n" "$QUEUE"
fi
exit "$code"
S
for c in setfont modprobe udevadm; do
  printf '#!/usr/bin/env bash\necho "%s $*" >>"$CALLS"\n' "$c" >"$stubs/$c"
done
chmod +x "$stubs"/*

# new_root <name> ; sets root, CALLS, QUEUE
new_root() {
  root="$tmp/$1"
  mkdir -p "$root/run/flux-iso" "$root/proc"
  echo "quiet" >"$root/proc/cmdline"
  export CALLS="$root/calls" QUEUE="$root/queue"
  : >"$CALLS"
  : >"$QUEUE"
}
with_gpu() { mkdir -p "$root/dev/dri"; : >"$root/dev/dri/card0"; }
run_session() { # run_session [ENV=...]; sets out
  out="$(env "$@" FLUX_ISO_ROOT="$root" PATH="$stubs:$PATH" bash "$session" 2>&1)" || true
  calls="$(cat "$CALLS")"
  flux_calls="$(grep -c '^flux-iso ' "$CALLS" || true)"
}

# --- cage with a GPU
new_root cage; with_gpu
run_session
assert_eq "cage: one flux-iso call" 1 "$flux_calls"
assert_contains "cage: live cage" "flux-iso --live cage" "$calls"
assert_contains "cage: experimental-install" "--experimental-install" "$calls"
assert_not_contains "cage: no dry-run" "--dry-run" "$calls"
assert_contains "cage: cage then foot" "cage -s -- foot -- " "$calls"
assert_contains "cage: farewell en" "The installer closed. Type flux-iso-session to open it again." "$out"
assert_contains "cage: farewell es" "El instalador se cerró. Escribí flux-iso-session para abrirlo de nuevo." "$out"
assert_eq "cage: no ttyS0 outside test mode" no "$([ -e "$root/dev/ttyS0" ] && echo yes || echo no)"

# --- no DRM
new_root nodri
run_session
assert_contains "nodri: setfont" "setfont ter-v20n" "$calls"
assert_contains "nodri: console" "flux-iso --live console" "$calls"
assert_contains "nodri: TERM=linux" "TERM=linux" "$calls"
assert_contains "nodri: experimental-install" "--experimental-install" "$calls"
assert_not_contains "nodri: no cage" "cage -s" "$calls"

# --- nomodeset
new_root nomodeset; with_gpu
echo "quiet nomodeset" >"$root/proc/cmdline"
run_session
assert_contains "nomodeset: console" "flux-iso --live console" "$calls"
assert_not_contains "nomodeset: no cage" "cage -s" "$calls"

# --- broken cage
new_root broken; with_gpu
run_session CAGE_BROKEN=1
assert_eq "broken: one flux-iso call" 1 "$flux_calls"
assert_contains "broken: console fallback" "flux-iso --live console" "$calls"
assert_not_contains "broken: no cage flux-iso" "flux-iso --live cage" "$calls"

# --- hung cage: bounded wait, then console
new_root hang; with_gpu
start=$SECONDS
run_session CAGE_HANG=1 FLUX_ISO_CAGE_TIMEOUT=1
assert_eq "hang: one flux-iso call" 1 "$flux_calls"
assert_contains "hang: console fallback" "flux-iso --live console" "$calls"
assert_not_contains "hang: no cage flux-iso" "flux-iso --live cage" "$calls"
if [ $((SECONDS - start)) -lt 20 ]; then r=bounded; else r=slow; fi
assert_eq "hang: returns promptly" bounded "$r"

# --- udevadm settle runs before the graphics check
new_root settle; with_gpu
run_session
assert_contains "settle: udevadm settle" "udevadm settle" "$calls"

# --- installer stderr is kept and shown on failure
new_root stderr; with_gpu
printf '1\n' >"$QUEUE"
run_session FAKE_ERR="cannot read this machine: boom"
assert_contains "stderr: shown on failure" "cannot read this machine: boom" "$out"
new_root stderrok; with_gpu
run_session FAKE_ERR="harmless noise"
assert_not_contains "stderr: hidden on success" "harmless noise" "$out"
new_root stderr75; with_gpu
printf '75\n0\n' >"$QUEUE"
run_session FAKE_ERR="relaunch noise"
assert_not_contains "stderr: hidden after relaunch" "relaunch noise" "$out"

# --- relaunch 75 then 0
new_root relaunch; with_gpu
echo "XKB_DEFAULT_LAYOUT=latam" >"$root/run/flux-iso/xkb.env"
printf '75\n0\n' >"$QUEUE"
run_session
assert_eq "relaunch: two calls" 2 "$flux_calls"
second="$(grep '^flux-iso ' "$CALLS" | sed -n 2p)"
first="$(grep '^flux-iso ' "$CALLS" | sed -n 1p)"
assert_contains "relaunch: resume path" "--resume $root/run/flux-iso/resume.json" "$second"
assert_contains "relaunch: xkb layout" "XKB=latam" "$second"
assert_not_contains "relaunch: first has no resume" "--resume" "$first"

# --- 75 75 0: single --resume
new_root relaunch3; with_gpu
printf '75\n75\n0\n' >"$QUEUE"
run_session
assert_eq "relaunch3: three calls" 3 "$flux_calls"
third="$(grep '^flux-iso ' "$CALLS" | sed -n 3p)"
assert_eq "relaunch3: single --resume" 1 "$(grep -o -e '--resume' <<<"$third" | wc -l)"

# --- bad resume (exit 2) -> one more start without --resume
new_root badresume; with_gpu
printf '75\n2\n0\n' >"$QUEUE"
run_session
assert_eq "badresume: three calls" 3 "$flux_calls"
third="$(grep '^flux-iso ' "$CALLS" | sed -n 3p)"
assert_not_contains "badresume: third has no resume" "--resume" "$third"
assert_contains "badresume: third is cage" "--live cage" "$third"

# --- exit 2 without resume: stop
new_root exit2; with_gpu
printf '2\n' >"$QUEUE"
run_session
assert_eq "exit2: one call" 1 "$flux_calls"

# --- bounded loop
new_root bounded; with_gpu
for _ in $(seq 100); do echo 75; done >"$QUEUE"
run_session
if [ "$flux_calls" -le 20 ] && [ "$flux_calls" -ge 2 ]; then r=bounded; else r="unbounded:$flux_calls"; fi
assert_eq "bounded: loop stops" bounded "$r"

# --- hostile xkb.env
new_root evil; with_gpu
cat >"$root/run/flux-iso/xkb.env" <<XEOF
XKB_DEFAULT_LAYOUT=\$(touch $root/pwned)
EVIL=1
XKB_DEFAULT_VARIANT=ok-1
XEOF
run_session
assert_eq "evil: no pwned file" no "$([ -e "$root/pwned" ] && echo yes || echo no)"
assert_contains "evil: EVIL not exported" "EVIL=" "$calls"
assert_not_contains "evil: EVIL value absent" "EVIL=1" "$calls"
assert_contains "evil: hostile layout dropped" "XKB=|" "$calls"

# --- fw_cfg test mode
new_root test; with_gpu
d="$root/sys/firmware/qemu_fw_cfg/by_name/opt/org.oarpy.flux-iso/test"
mkdir -p "$d"
echo 1 >"$d/raw"
run_session
tty="$(cat "$root/dev/ttyS0")"
assert_contains "test: dry-run" "--dry-run" "$calls"
assert_contains "test: modprobe" "modprobe qemu_fw_cfg" "$calls"
assert_contains "test: marker session" "FLUX-ISO-TEST session=cage" "$tty"
assert_contains "test: marker ready" "FLUX-ISO-TEST ready" "$tty"
assert_contains "test: marker screen" "FLUX-ISO-TEST screen=welcome" "$tty"
assert_contains "test: marker exit" "FLUX-ISO-TEST exit=0" "$tty"

# --- static files
z="$repo/iso/profile/airootfs/root/.zlogin.append"
assert_contains "zlogin tty1" "/dev/tty1" "$(cat "$z")"
assert_contains "zlogin session-ran" "session-ran" "$(cat "$z")"
assert_contains "foot font" "font=" "$(cat "$repo/iso/profile/airootfs/etc/xdg/foot/foot.ini")"

echo "session_test: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
