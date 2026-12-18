#!/usr/bin/env bash
# Tests for firstboot/flux-firstboot and its unit, against a fake root and stub commands.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fb="$(dirname "$here")"
script="$fb/flux-firstboot"
unit="$fb/flux-firstboot.service"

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
assert_file() { # label path
  if [ -e "$2" ]; then PASS=$((PASS + 1)); else FAIL=$((FAIL + 1)); echo "FAIL: $1 (missing $2)"; fi
}
assert_nofile() {
  if [ ! -e "$2" ]; then PASS=$((PASS + 1)); else FAIL=$((FAIL + 1)); echo "FAIL: $1 (exists $2)"; fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# --- fixture ---------------------------------------------------------------
setup() { # fresh root + stubs; sets R, calls, bin
  R="$tmp/root-$1"; rm -rf "$R"
  bin="$R.bin"; rm -rf "$bin"; mkdir -p "$bin" "$R.q"
  calls="$R.calls"; : >"$calls"
  export R calls bin
  mkdir -p "$R/etc/flux-iso" "$R/home/ana/.cache/flux-installer/install" "$R/proc"
  printf 'FLUX_USER=ana\nFLUX_COMPOSITORS="niri"\nFLUX_OPTIONAL_PKGS='"'"'zen-browser-bin glab'"'"'\n' >"$R/etc/flux-iso/firstboot.env"
  echo "quiet splash" >"$R/proc/cmdline"
  cat >"$R/home/ana/.cache/flux-installer/install/install.sh" <<'S'
#!/usr/bin/env bash
{ echo "COMP=${FLUX_COMPOSITORS-}"; echo "PKGS=${FLUX_OPTIONAL_PKGS-}"; echo "ARGS=$#"; } >>"$CALLS_FILE"
echo install >>"$CALLS_FILE"
q="$QDIR/install"
code=0
if [ -s "$q" ]; then code="$(head -n1 "$q")"; sed -i 1d "$q"; fi
if [ "$code" = 0 ] && [ -z "${NO_VERSION:-}" ]; then
  mkdir -p "$FAKE_HOME/.local/state/flux"; echo v >"$FAKE_HOME/.local/state/flux/version"
fi
exit "$code"
S
  stub runuser 'shift 3; exec "$@"'
  stub id 'if [ "${1:-}" = -u ]; then shift; fi; echo "${ID_U:-1000}"'
  stub getent "echo 'ana:x:1000:1000::$R/home/ana:/bin/bash'"
  stub systemctl 'echo "systemctl $*" >>"$calls"'
  stub sudo 'echo "sudo $*" >>"$calls"; "$@"'
  stub nm-online 'echo nm-online >>"$calls"; [ "${NM_FAIL:-0}" = 0 ]'
  stub nmtui 'echo nmtui >>"$calls"; touch "$R.online"'
  stub curl '
case "$*" in
  *releases/latest*)
    echo "curl-release $*" >>"$calls"
    [ "${RELEASE_FAIL:-0}" = 0 ] || exit 22
    printf %s "${RELEASE_URL-https://github.com/oarpy/flux/releases/tag/v9.9.9}"; exit 0 ;;
esac
if [ "${OFFLINE_UNTIL_NMTUI:-0}" = 1 ] && [ ! -e "$R.online" ]; then exit 6; fi; exit 0'
  stub git 'echo "git $*" >>"$calls"; case " $* " in *" fetch "*) [ "${FETCH_FAIL:-0}" = 0 ] ;; esac'
  stub systemd-run '
echo "systemd-run $*" >>"$calls"
q="$QDIR/result"
if [ -s "$q" ]; then
  r="$(head -n1 "$q")"; sed -i 1d "$q"
  if [ "$r" != none ]; then
    mkdir -p "$R/home/ana/.local/state/flux-firstboot"
    echo "$r" >"$R/home/ana/.local/state/flux-firstboot/result"
  fi
fi'
  export FAKE_HOME="$R/home/ana" QDIR="$R.q" CALLS_FILE="$calls" FLUX_FIRSTBOOT_ROOT="$R" PATH="$bin:$PATH_ORIG"
}
PATH_ORIG="$PATH"
stub() { printf '#!/usr/bin/env bash\n%s\n' "$2" >"$bin/$1"; chmod +x "$bin/$1"; }
queue() { printf '%s\n' "${@:2}" >"$QDIR/$1"; } # queue result|install values...
calls_text() { cat "$calls"; }
count() { grep -c -- "$1" "$calls" || true; }
state="var/lib/flux-iso/firstboot.state"
issue="etc/issue.d/flux-firstboot.issue"
res="home/ana/.local/state/flux-firstboot/result"
boot() { local rc=0; bash "$script" --boot >"$R.out" 2>&1 || rc=$?; echo "$rc" >"$R.rc"; }
run() { local rc=0; bash "$script" "$@" >"$R.out" 2>&1 <"$R.in" || rc=$?; echo "$rc" >"$R.rc"; }

# --- parser ----------------------------------------------------------------
setup parse
printf '# comment\r\n\r\nFLUX_USER="$(touch %s/pwned)"\r\nFLUX_COMPOSITORS=niri\r\nOTHER=1\r\n' "$R" >"$R/etc/flux-iso/firstboot.env"
boot
assert_nofile "no command substitution" "$R/pwned"
assert_eq "boot exits 0" 0 "$(cat "$R.rc")"
assert_eq "invalid user: no session" 0 "$(count systemd-run)"
assert_file "invalid user: issue" "$R/$issue"
assert_nofile "invalid user: no disable" "$R/$state"
assert_eq "invalid user: still enabled" 0 "$(count 'systemctl disable')"

setup parse2
printf 'FLUX_USER=ana\r\nFLUX_COMPOSITORS="hyprland"\r\nFLUX_OPTIONAL_PKGS=a b\r\nUNKNOWN="x"\r\n' >"$R/etc/flux-iso/firstboot.env"
printf 'r\n' >"$R.in"
run --run
assert_contains "CRLF stripped: the user is found" "install" "$(calls_text)"
assert_contains "an old env file never preselects the compositor or the apps" $'COMP=\nPKGS=\n' "$(calls_text)"

# A compositor or apps in the environment never reach Flux's installer either.
setup inherited
printf 'r\n' >"$R.in"
FLUX_COMPOSITORS=sway FLUX_OPTIONAL_PKGS=glab run --run
assert_contains "inherited values are dropped" $'COMP=\nPKGS=\n' "$(calls_text)"

# --- --boot ----------------------------------------------------------------
setup noenv
rm "$R/etc/flux-iso/firstboot.env"
boot
assert_eq "no env: exit 0" 0 "$(cat "$R.rc")"
assert_eq "no env: no systemd-run" 0 "$(count systemd-run)"

setup statedone
mkdir -p "$R/var/lib/flux-iso"; echo "done" >"$R/$state"
boot
assert_contains "state: disable" "systemctl disable flux-firstboot.service" "$(calls_text)"
assert_eq "state: no systemd-run" 0 "$(count systemd-run)"

setup cage
mkdir -p "$R/dev/dri"; touch "$R/dev/dri/card0"
queue result "done"
boot
t="$(calls_text)"
assert_contains "cage: User" "User=ana" "$t"
assert_contains "cage: PAMName" "PAMName=login" "$t"
assert_contains "cage: TTYPath" "TTYPath=/dev/tty1" "$t"
assert_contains "cage: cmd" "/usr/bin/cage -s -- /usr/bin/foot -- /usr/local/bin/flux-firstboot --run" "$t"
assert_contains "cage: disable" "systemctl disable flux-firstboot.service" "$t"
assert_eq "cage: state" "done" "$(cat "$R/$state")"
assert_nofile "cage: no issue" "$R/$issue"

setup nodri
queue result "done"
boot
assert_eq "no dri: one run" 1 "$(count systemd-run)"
assert_not_contains "no dri: console" "cage" "$(calls_text)"
assert_contains "no dri: console cmd" "/usr/local/bin/flux-firstboot --run" "$(calls_text)"

setup nomodeset
mkdir -p "$R/dev/dri"; touch "$R/dev/dri/card0"; echo "quiet nomodeset" >"$R/proc/cmdline"
queue result "done"
boot
assert_not_contains "nomodeset: console" "cage" "$(calls_text)"

setup fallback
mkdir -p "$R/dev/dri"; touch "$R/dev/dri/card0"
queue result none later
boot
t="$(calls_text)"
assert_eq "fallback: two rounds" 2 "$(count systemd-run)"
assert_eq "fallback: one cage" 1 "$(count cage)"
assert_eq "fallback: second is console" "systemd-run" "$(grep systemd-run "$calls" | tail -n1 | cut -d' ' -f1)"
assert_not_contains "fallback: no disable" "systemctl disable" "$t"
assert_nofile "fallback: no state" "$R/$state"
assert_contains "later: console hint" "flux-firstboot" "$(cat "$R/$issue")"

setup discard
queue result discard
boot
assert_contains "discard: disable" "systemctl disable flux-firstboot.service" "$(calls_text)"
assert_eq "discard: state" discarded "$(cat "$R/$state")"
assert_contains "discard: issue" "flux-firstboot" "$(cat "$R/$issue")"

setup xkb
mkdir -p "$R/etc/X11/xorg.conf.d"
cat >"$R/etc/X11/xorg.conf.d/00-keyboard.conf" <<'X'
Section "InputClass"
        Identifier "system-keyboard"
        MatchIsKeyboard "on"
        Option "XkbLayout" "latam"
        Option "XkbModel" "pc105"
EndSection
X
queue result later
boot
assert_contains "xkb layout" "Environment=XKB_DEFAULT_LAYOUT=latam" "$(calls_text)"
assert_contains "xkb model" "Environment=XKB_DEFAULT_MODEL=pc105" "$(calls_text)"
assert_not_contains "xkb: no empty variant" "XKB_DEFAULT_VARIANT" "$(calls_text)"

setup baduser
printf 'FLUX_USER=root;rm\n' >"$R/etc/flux-iso/firstboot.env"
boot
assert_eq "bad user: no session" 0 "$(count systemd-run)"
assert_contains "bad user: reason" "FLUX_USER" "$(cat "$R/$issue")"
assert_eq "bad user: no disable" 0 "$(count 'systemctl disable')"

setup missinginstall
rm "$R/home/ana/.cache/flux-installer/install/install.sh"
boot
assert_eq "no install.sh: no session" 0 "$(count systemd-run)"
assert_contains "no install.sh: reason" "install.sh" "$(cat "$R/$issue")"
assert_eq "no install.sh: no disable" 0 "$(count 'systemctl disable')"

setup dm
mkdir -p "$R/etc/systemd/system"; touch "$R/etc/systemd/system/display-manager.service"
queue result "done"
boot
assert_contains "dm: started" "systemctl start --no-block display-manager.service" "$(calls_text)"

setup nodm
queue result "done"
boot
assert_not_contains "no dm: not started" "display-manager" "$(calls_text)"

# --- --run -----------------------------------------------------------------
setup online
echo >"$R.in"
run --run
t="$(calls_text)"
assert_contains "run: Flux asks for the compositor and the apps" $'COMP=\nPKGS=\n' "$t"
assert_contains "run: no args" "ARGS=0" "$t"
assert_eq "run: result" "done" "$(cat "$R/$res")"
assert_eq "run: exit" 0 "$(cat "$R.rc")"

setup offline
export OFFLINE_UNTIL_NMTUI=1
echo >"$R.in"
run --run
unset OFFLINE_UNTIL_NMTUI
assert_eq "offline: nmtui once" 1 "$(count nmtui)"
assert_eq "offline: install ran" 1 "$(count '^install$')"

setup retry
queue install 1 0
printf 'r\n' >"$R.in"
run --run
assert_eq "retry: install twice" 2 "$(count '^install$')"
assert_eq "retry: done" "done" "$(cat "$R/$res")"

setup later
queue install 1
printf 'l\n' >"$R.in"
run --run
assert_eq "later" later "$(cat "$R/$res")"

setup discardrun
queue install 1
printf 'd\ny\n' >"$R.in"
run --run
assert_eq "discard y" discard "$(cat "$R/$res")"

setup discardno
queue install 1
printf 'd\nn\nl\n' >"$R.in"
run --run
assert_eq "discard n then later" later "$(cat "$R/$res")"

setup eof
queue install 1
: >"$R.in"
run --run
assert_eq "eof is later" later "$(cat "$R/$res")"

setup asroot
export ID_U=0
echo >"$R.in"
run --run
unset ID_U
assert_eq "root: exit 1" 1 "$(cat "$R.rc")"
assert_eq "root: no install" 0 "$(count '^install$')"

setup manual
echo >"$R.in"
run
t="$(calls_text)"
assert_contains "manual: disable" "sudo systemctl disable flux-firstboot.service" "$t"
assert_contains "manual: rm issue" "sudo rm -f" "$t"
assert_eq "manual: state" "done" "$(cat "$R/$state")"

# I1: install.sh exits 0 without installing (user quit) is not done
setup quit
queue install 0
export NO_VERSION=1
printf 'l\n' >"$R.in"
run --run
unset NO_VERSION
assert_eq "quit is not done" later "$(cat "$R/$res")"

setup quitmanual
queue install 0
export NO_VERSION=1
printf 'l\n' >"$R.in"
run
unset NO_VERSION
assert_not_contains "quit manual: no disable" "systemctl disable" "$(calls_text)"

# I3: Flux already installed at boot (e.g. Restart) -> done, nothing started
setup installed
mkdir -p "$R/home/ana/.local/state/flux"; echo v >"$R/home/ana/.local/state/flux/version"
mkdir -p "$R/dev/dri"; touch "$R/dev/dri/card0"
boot
assert_eq "installed: no session" 0 "$(count systemd-run)"
assert_contains "installed: disable" "systemctl disable flux-firstboot.service" "$(calls_text)"
assert_eq "installed: state" "done" "$(cat "$R/$state")"

# M1: result is read as the user, only regular files, and bounded
setup symlink
mkdir -p "$R/home/ana/.local/state/flux-firstboot"
echo "done" >"$R/secret"
queue result none
# a symlink planted before boot is removed (as the user) and never trusted
ln -s "$R/secret" "$R/$res"
boot
assert_nofile "symlink result removed" "$R/$res"
assert_nofile "symlink not trusted: no state" "$R/$state"

setup fifo
queue result none
mkdir -p "$R/home/ana/.local/state/flux-firstboot"
mkfifo "$R/$res"
if timeout 20 bash "$script" --boot >/dev/null 2>&1; then PASS=$((PASS + 1)); else FAIL=$((FAIL + 1)); echo "FAIL: fifo result hangs or fails boot"; fi
assert_nofile "fifo state" "$R/$state"

# --- latest release --------------------------------------------------------
clone_dir() { echo "$R/home/ana/.cache/flux-installer"; }
line_of() { grep -n -- "$1" "$calls" | head -n1 | cut -d: -f1; }

setup release
echo >"$R.in"
run --run
t="$(calls_text)"
assert_contains "release: asks GitHub for the latest release" "curl-release" "$t"
assert_contains "release: fetches its tag" "git -C $(clone_dir) fetch --quiet --depth 1 origin refs/tags/v9.9.9" "$t"
assert_contains "release: moves the clone to it" "git -C $(clone_dir) reset --quiet --hard FETCH_HEAD" "$t"
assert_eq "release: fetched before the installer runs" 1 "$([ "$(line_of ' fetch ')" -lt "$(line_of '^install$')" ] && echo 1 || echo 0)"
assert_contains "release: names it" "v9.9.9" "$(cat "$R.out")"
assert_eq "release: installed" "done" "$(cat "$R/$res")"

setup norelease
export RELEASE_FAIL=1
echo >"$R.in"
run --run
unset RELEASE_FAIL
assert_eq "no release: no git" 0 "$(count '^git ')"
assert_eq "no release: the ISO's copy is installed" 1 "$(count '^install$')"
assert_contains "no release: says so" "ISO" "$(cat "$R.out")"

for bad in "https://github.com/oarpy/flux/releases" "https://github.com/oarpy/flux/releases/tag/v1;touch\ x" \
  "https://github.com/oarpy/flux/releases/tag/main" "https://github.com/oarpy/flux/releases/tag/"; do
  setup badtag
  export RELEASE_URL="$bad"
  echo >"$R.in"
  run --run
  unset RELEASE_URL
  assert_eq "bad redirect $bad: no git" 0 "$(count '^git ')"
  assert_eq "bad redirect $bad: install ran" 1 "$(count '^install$')"
done

setup fetchfail
export FETCH_FAIL=1
echo >"$R.in"
run --run
unset FETCH_FAIL
assert_eq "fetch fails: no reset" 0 "$(count ' reset ')"
assert_eq "fetch fails: the ISO's copy is installed" 1 "$(count '^install$')"
assert_contains "fetch fails: says so" "ISO" "$(cat "$R.out")"

setup retryfetch
queue install 1 0
printf 'r\n' >"$R.in"
run --run
assert_eq "retry: the release is fetched once" 1 "$(count ' fetch ')"

setup offlinefetch
export OFFLINE_UNTIL_NMTUI=1
echo >"$R.in"
run --run
unset OFFLINE_UNTIL_NMTUI
assert_eq "offline: fetched once online" 1 "$([ "$(line_of '^nmtui$')" -lt "$(line_of 'curl-release')" ] && echo 1 || echo 0)"

setup fetchmode
: >"$R.in"
run --fetch
assert_eq "--fetch: exit 0" 0 "$(cat "$R.rc")"
assert_contains "--fetch: fetches the release" "refs/tags/v9.9.9" "$(calls_text)"
assert_eq "--fetch: never runs the installer" 0 "$(count '^install$')"
assert_eq "--fetch: no session" 0 "$(count systemd-run)"

setup fetchmodefail
export RELEASE_FAIL=1
: >"$R.in"
run --fetch
unset RELEASE_FAIL
assert_eq "--fetch without a release: exit 1" 1 "$(cat "$R.rc")"

setup fetchroot
export ID_U=0
: >"$R.in"
run --fetch
unset ID_U
assert_eq "--fetch as root: exit 1" 1 "$(cat "$R.rc")"
assert_eq "--fetch as root: no git" 0 "$(count '^git ')"

setup bootnofetch
queue result "done"
boot
assert_eq "--boot (root) never fetches" 0 "$(count '^git ')"

# I2: the unit must not be ordered before the display manager (Flux starts sddm from inside the session)
assert_not_contains "unit not before DM" "display-manager" "$(grep '^Before=' "$unit")"
assert_not_contains "unit not before sddm" "sddm" "$(grep '^Before=' "$unit")"

# --- unit ------------------------------------------------------------------
u="$(cat "$unit")"
assert_contains "unit oneshot" "Type=oneshot" "$u"
assert_contains "unit exec" "ExecStart=/usr/local/bin/flux-firstboot --boot" "$u"
assert_contains "unit condition" "ConditionPathExists=/etc/flux-iso/firstboot.env" "$u"
assert_contains "unit before" "getty@tty1.service" "$(grep '^Before=' "$unit")"
assert_contains "unit wantedby" "WantedBy=multi-user.target" "$u"

echo "firstboot_test: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
