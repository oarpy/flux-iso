# FLUX_COMPOSITORS Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let a caller fix the compositor(s) the Flux installer targets with `FLUX_COMPOSITORS`, and pin with a test that `FLUX_OPTIONAL_PKGS` preselects optional apps in the interactive TUI.

**Architecture:** `init_compositor_detection` in `install/modules/ui.sh` gains a first branch that reads `FLUX_COMPOSITORS`, keeps only known compositor ids, and sets `SELECTED_COMPOSITORS` without running detection. Nothing else changes: `install_dependencies` already installs the packages of `SELECTED_COMPOSITORS`. `FLUX_OPTIONAL_PKGS` already reaches the TUI (`set_optional_pkgs` → `CTX_OPTIONAL_SELECTED` → `load_real_state`); only a test is added.

**Tech Stack:** Bash, Python 3 (`unittest`), the existing test scripts in `install/tests/`.

**Spec:** `/home/adrao/Projects/flux-workspace/flux-iso/docs/superpowers/specs/2026-12-17-flux-iso-design.md` (section "Flux en el sistema nuevo", "Cambios necesarios en Flux").

## Global Constraints

- Repo: `/home/adrao/Projects/flux-workspace/flux`, branch `trunk`.
- Commits carry no Claude attribution (no `Co-Authored-By`, no "Generated with"); commit as `git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit ...`.
- Known compositor ids, exactly: `hyprland niri sway mango umbriel`.
- `FLUX_COMPOSITORS` is a space-separated list, like `FLUX_OPTIONAL_PKGS`.

## Review Focus

- `FLUX_COMPOSITORS` set to only unknown names (`"kde"`) → behaves exactly as if unset (detection runs).
- Duplicates and case (`"Hyprland hyprland"`) → one `hyprland`; ids are matched lowercase.
- A running compositor that differs from `FLUX_COMPOSITORS` → `FLUX_COMPOSITORS` wins (the caller asked for it).
- Empty string (`FLUX_COMPOSITORS=""`) → same as unset.
- `FLUX_COMPOSITORS="mango"` with nothing installed → `UNSUPPORTED_COMPOSITOR_DETECTED` stays `false`, so the TUI does not block Install.

---

### Task 1: `FLUX_COMPOSITORS` in compositor detection

**Files:**
- Modify: `install/modules/ui.sh` (`init_compositor_detection`, around line 207)
- Create: `install/tests/compositors_env_test.sh`
- Modify: `docs/installation/installation.md` (plain-mode section, next to `FLUX_OPTIONAL_PKGS`)

**Interfaces:**
- Consumes: `compositor_package_name`, `pm_is_installed` (stubbed in the test).
- Produces: after `init_compositor_detection`, `SELECTED_COMPOSITORS` (array), `DETECTED_COMPOSITOR_LABEL` (comma-joined ids), `MULTIPLE_COMPOSITORS_DETECTED=false`, `UNSUPPORTED_COMPOSITOR_DETECTED=false` when `FLUX_COMPOSITORS` names at least one known id.

- [ ] **Step 1: Write the failing test** `install/tests/compositors_env_test.sh`, in the style of `install/tests/display_manager_test.sh` (own `assert_eq`, `PASS`/`FAIL` counters, exit 1 on any failure). A helper runs a snippet in `bash -c` that defines `t() { printf "%s" "$1"; }`, `pm_is_installed() { return 1; }`, `pgrep() { return 1; }`, sources `install/modules/deps.sh` and `install/modules/ui.sh`, unsets `XDG_CURRENT_DESKTOP DESKTOP_SESSION HYPRLAND_INSTANCE_SIGNATURE SWAYSOCK MANGO_INSTANCE_SIGNATURE UMBRIEL_SOCKET`, points `XDG_STATE_HOME` at a fresh temp dir, runs `init_compositor_detection` and prints `"${SELECTED_COMPOSITORS[*]}|$DETECTED_COMPOSITOR_LABEL|$UNSUPPORTED_COMPOSITOR_DETECTED"`. Cases:

```bash
assert_eq "single"            "mango|mango|false"                  "$(detect 'FLUX_COMPOSITORS=mango')"
assert_eq "several"           "hyprland niri|hyprland,niri|false"  "$(detect 'FLUX_COMPOSITORS="hyprland niri"')"
assert_eq "dedupe+lowercase"  "hyprland|hyprland|false"            "$(detect 'FLUX_COMPOSITORS="Hyprland hyprland"')"
assert_eq "unknown dropped"   "sway|sway|false"                    "$(detect 'FLUX_COMPOSITORS="kde sway"')"
assert_eq "only unknown=unset" "$(detect '')"                       "$(detect 'FLUX_COMPOSITORS=kde')"
assert_eq "empty=unset"       "$(detect '')"                       "$(detect 'FLUX_COMPOSITORS=')"
assert_eq "beats running"     "niri|niri|false"                    "$(detect 'FLUX_COMPOSITORS=niri; HYPRLAND_INSTANCE_SIGNATURE=x')"
```

(`detect` takes a string of assignments evaluated before `init_compositor_detection`.)

- [ ] **Step 2: Run it and see it fail**

Run: `bash install/tests/compositors_env_test.sh`
Expected: FAIL lines for "single", "several", "dedupe+lowercase", "unknown dropped", "beats running".

- [ ] **Step 3: Implement** at the top of `init_compositor_detection` in `install/modules/ui.sh`: when `FLUX_COMPOSITORS` holds at least one known id (lowercased, first occurrence kept, order kept), set `SELECTED_COMPOSITORS` to them, `DETECTED_COMPOSITOR_LABEL` to the comma-joined ids, `MULTIPLE_COMPOSITORS_DETECTED=false`, `UNSUPPORTED_COMPOSITOR_DETECTED=false`, and `return 0`. Otherwise fall through to today's detection untouched. Add a two-line comment saying who sets it (flux-iso's first boot) and that it wins over detection.

- [ ] **Step 4: Run the test and the neighbours**

Run: `bash install/tests/compositors_env_test.sh && bash install/tests/display_manager_test.sh && bash install/tests/optional_pkgs_test.sh`
Expected: each prints its pass count and exits 0.

- [ ] **Step 5: Document** in `docs/installation/installation.md`, right after the `FLUX_OPTIONAL_PKGS` example: one sentence and one example, `FLUX_COMPOSITORS="niri" bash install/install.sh`, saying it picks the compositor(s) instead of detecting the running one and accepts `hyprland`, `niri`, `sway`, `mango`, `umbriel`.

- [ ] **Step 6: Commit**

```bash
git add install/modules/ui.sh install/tests/compositors_env_test.sh docs/installation/installation.md
git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit -m "feat(installer): choose the compositor with FLUX_COMPOSITORS"
```

### Task 2: Pin that `FLUX_OPTIONAL_PKGS` preselects apps in the TUI

**Files:**
- Modify: `install/tests/tui_test.py`

**Interfaces:**
- Consumes: `tui.load_real_state(context_path) -> InstallerState`, `tui.load_optional_catalog`.
- Produces: nothing new.

- [ ] **Step 1: Write the test** `test_context_optional_selection_is_kept` in a new `class OptionalSelectionTests(unittest.TestCase)`: write a context JSON to a temp file with `project_root=str(REPO)`, `modules_dir=str(REPO / "install" / "modules")` and `optional_selected=["zen-browser-bin", "glab", "not-in-catalog"]`; assert `load_real_state(path).optional_selected == ["zen-browser-bin", "glab"]`.

- [ ] **Step 2: Write the end-to-end test** `test_env_reaches_context`: run `bash -c` that sources `install/modules/deps.sh` with `PROJECT_ROOT=REPO`, does `read -r -a r <<< "$FLUX_OPTIONAL_PKGS"; set_optional_pkgs "${r[@]}"; printf '%s\n' "${OPTIONAL_PKGS[@]}"` with `FLUX_OPTIONAL_PKGS="glab zen-browser-bin bogus"`; assert the output contains `glab` and `zen-browser-bin` and not `bogus` (`set_optional_pkgs` may also add the apps they require, so do not assert the exact list).

- [ ] **Step 3: Run them**

Run: `python3 install/tests/tui_test.py OptionalSelectionTests -v`
Expected: 2 tests, OK. (They pass without code changes; if either fails, stop and report: the spec assumes this path works.)

- [ ] **Step 4: Commit**

```bash
git add install/tests/tui_test.py
git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit -m "test(installer): FLUX_OPTIONAL_PKGS preselects apps in the TUI"
```

- [ ] **Step 5: Push** only when the user says so: `git push origin trunk`.
