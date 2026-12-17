#!/usr/bin/env bash
# Merge the iso/profile overlay onto archiso's releng profile and build the ISO.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(dirname "$here")"

prepare_only=0
releng=/usr/share/archiso/configs/releng
overlay="$here/profile"
flux_src=https://github.com/oarpy/flux.git
flux_commit=""
binary="$repo/target/release/flux-iso"
firstboot="$repo/firstboot"
work="$here/work"
out="$here/out"
flux_url=https://github.com/oarpy/flux.git

usage() {
  cat <<'U'
Usage: iso/build.sh [--prepare-only] [--releng DIR] [--overlay DIR]
                    [--flux-src SRC] [--flux-commit SHA] [--binary FILE]
                    [--firstboot DIR] [--work DIR] [--out DIR] [-h|--help]
U
}
die() { echo "build.sh: $*" >&2; exit 1; }
need_arg() { [ "$#" -ge 2 ] || { echo "build.sh: $1 needs a value" >&2; exit 2; }; }

while [ "$#" -gt 0 ]; do
  case "$1" in
    --prepare-only) prepare_only=1; shift ;;
    --releng) need_arg "$@"; releng=$2; shift 2 ;;
    --overlay) need_arg "$@"; overlay=$2; shift 2 ;;
    --flux-src) need_arg "$@"; flux_src=$2; shift 2 ;;
    --flux-commit) need_arg "$@"; flux_commit=$2; shift 2 ;;
    --binary) need_arg "$@"; binary=$2; shift 2 ;;
    --firstboot) need_arg "$@"; firstboot=$2; shift 2 ;;
    --work) need_arg "$@"; work=$2; shift 2 ;;
    --out) need_arg "$@"; out=$2; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) echo "build.sh: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

# Refuse dangerous work dirs before anything is removed (this runs under sudo).
[ -n "$work" ] || die "--work must not be empty"
[[ "$work" == /* ]] || die "--work must be an absolute path: $work"
work="$(realpath -m -- "$work")"
[ "$work" != / ] || die "--work must not be /"

# 1. Privilege checks before touching anything.
if [ "$prepare_only" -eq 0 ]; then
  [ "$(id -u)" -eq 0 ] || die "needs root (run: sudo ./iso/build.sh)"
  command -v mkarchiso >/dev/null 2>&1 || die "archiso is not installed"
fi

# 2. Inputs.
if [ -z "$flux_commit" ]; then
  [ -r "$here/flux-commit" ] || die "missing $here/flux-commit"
  flux_commit="$(tr -d '[:space:]' <"$here/flux-commit")"
fi
[[ "$flux_commit" =~ ^[0-9a-f]{40}$ ]] || die "invalid Flux commit '$flux_commit' (need 40 lowercase hex digits)"
if [ ! -x "$binary" ] || ! grep -q '^flux-iso ' < <("$binary" --version 2>/dev/null | head -n1); then
  die "build the binary first: cargo build --release ($binary)"
fi
[ -d "$releng" ] || die "releng profile not found: $releng"
[ -f "$releng/profiledef.sh" ] || die "not a releng profile (no profiledef.sh): $releng"
for f in flux-firstboot flux-firstboot.service; do
  [ -f "$firstboot/$f" ] || die "missing $firstboot/$f"
done

# 3. Fresh profile = releng + overlay.
profile="$work/profile"
rm -rf "${profile:?}"
mkdir -p "$work"
cp -a "$releng" "$profile"

if [ -d "$overlay/airootfs" ]; then
  while IFS= read -r -d '' f; do
    rel="${f#"$overlay/airootfs/"}"
    if [[ "$rel" == *.append ]]; then
      dest="$profile/airootfs/${rel%.append}"
      mkdir -p "$(dirname "$dest")"
      cat "$f" >>"$dest"
    else
      dest="$profile/airootfs/$rel"
      mkdir -p "$(dirname "$dest")"
      cp -a "$f" "$dest"
    fi
  done < <(find "$overlay/airootfs" \( -type f -o -type l \) -print0 | sort -z)
fi

if [ -f "$overlay/packages.extra" ]; then
  pk="$profile/packages.x86_64"
  touch "$pk"
  [ -z "$(tail -c1 "$pk")" ] || echo >>"$pk"
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    [[ "$line" =~ ^[[:space:]]*(#|$) ]] && continue
    grep -qxF -- "$line" "$pk" || echo "$line" >>"$pk"
  done <"$overlay/packages.extra"
fi

if [ -f "$overlay/profiledef.append.sh" ]; then
  cat "$overlay/profiledef.append.sh" >>"$profile/profiledef.sh"
fi

# 4. Binary and firstboot files.
air="$profile/airootfs"
mkdir -p "$air/usr/local/bin" "$air/usr/share/flux-iso/firstboot"
cp "$binary" "$air/usr/local/bin/flux-iso"
cp "$firstboot/flux-firstboot" "$firstboot/flux-firstboot.service" "$air/usr/share/flux-iso/firstboot/"

# 5. Pinned Flux clone.
clone="$air/usr/share/flux-iso/flux"
rm -rf "${clone:?}"
git clone --quiet --no-checkout "$flux_src" "$clone" || die "cannot clone Flux from $flux_src"
if ! git -C "$clone" checkout --quiet --detach "$flux_commit" 2>/dev/null; then
  head="$(git -C "$clone" rev-parse HEAD 2>/dev/null || echo unknown)"
  die "Flux clone is at $head, iso/flux-commit says $flux_commit"
fi
head="$(git -C "$clone" rev-parse HEAD)"
[ "$head" = "$flux_commit" ] || die "Flux clone is at $head, iso/flux-commit says $flux_commit"
git -C "$clone" remote set-url origin "$flux_url"
[ -z "$(git -C "$clone" status --porcelain)" ] || die "Flux clone is not clean after checkout"

# 6. mkarchiso copies airootfs without modes: list executables explicitly.
{
  echo
  echo "# --- executable files of the Flux clone ---"
  while IFS= read -r -d '' entry; do
    mode="${entry%% *}"
    path="${entry#*$'\t'}"
    [ "$mode" = 100755 ] || continue
    esc="${path//\\/\\\\}"
    esc="${esc//\"/\\\"}"
    esc="${esc//\$/\\\$}"
    esc="${esc//\`/\\\`}"
    printf 'file_permissions["/usr/share/flux-iso/flux/%s"]="0:0:755"\n' "$esc"
  done < <(git -C "$clone" ls-files -s -z)
} >>"$profile/profiledef.sh"

# 7. Stop here or build.
if [ "$prepare_only" -eq 1 ]; then
  echo "$profile"
  exit 0
fi

mkdir -p "$out"
# mkarchiso skips stages it marked done: never reuse its state.
rm -rf "${work:?}/mkarchiso"
mkarchiso -v -w "$work/mkarchiso" -o "$out" "$profile"
# shellcheck disable=SC2012
iso="$(ls -t "$out"/*.iso 2>/dev/null | head -n1 || true)"
[ -n "$iso" ] || die "mkarchiso produced no ISO in $out"
(cd "$out" && sha256sum "$(basename "$iso")" >"$(basename "$iso").sha256")
# Run under sudo: hand the result back to the invoking user, so test-qemu.sh
# (run without sudo) can write its work dirs under out/.
if [ -n "${SUDO_UID:-}" ]; then
  chown "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" "$out" "$iso" "$iso.sha256"
fi
echo "$iso"
