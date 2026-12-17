# flux-iso ISO and First Boot Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A bootable UEFI ISO that opens the `flux-iso` installer in `cage` + `foot` (console fallback), with a Wi-Fi step and the step-2 keymap applied live, carrying a pinned Flux clone and the `flux-firstboot` service that installs Flux on the new system's first boot; plus a QEMU+OVMF smoke test and a CI workflow that publishes the ISO.

**Architecture:** Four pieces. (1) The binary learns to be the live session: `--live cage|console` turns on the side effects that only make sense on the ISO (ready/screen marker files, `loadkeys`, Wi-Fi through iwd over `busctl`, relaunch with exit code 75 + a resume file when cage must restart with a new XKB layout); a `Screen::Network` sits between Welcome and step 1 when offline. (2) `iso/` is an *overlay* on archiso's `releng` profile, merged by `iso/build.sh` at build time (no vendored releng), which also drops in the release binary, the firstboot files and a git clone of Flux checked against `iso/flux-commit`; `flux-iso-session` (run from root's tty1 login) starts cage+foot or the console and loops on relaunches. (3) `firstboot/` is a bash script + oneshot unit: as root at boot it starts a transient `systemd-run` session for the new user on tty1 (cage+foot, or console) that runs Flux's own `install.sh`, then disables itself, keeps itself for the next boot, or leaves a console message. (4) `iso/test-qemu.sh` boots the ISO headless in simulation (triggered by a QEMU fw_cfg flag) and checks serial markers, a screendump and that the blank disk was never written; `.github/workflows/iso.yml` builds in an Arch container.

**Tech Stack:** Rust (existing crate: `ratatui` 0.30 + its `crossterm` 0.29, `serde`, `serde_json`, `unicode-width`; dev `insta`, `tempfile`) — no new crates. Bash for scripts and tests (own assert helpers, stub commands on `PATH`, fake root prefix). archiso `releng`, `cage`, `foot`, `iwd` (via `busctl` JSON), systemd, QEMU + OVMF, GitHub Actions.

**Spec:** `/home/adrao/Projects/flux-workspace/flux-iso/docs/superpowers/specs/2026-12-17-flux-iso-design.md` (Spanish; sections "Arranque", "Pantalla de bienvenida" (paso Red), "El asistente" row 2, "Primer arranque", "Flux en el sistema nuevo", "Estructura del proyecto", "Pruebas") and roadmap row 5 in `docs/superpowers/plans/2026-12-17-flux-iso-roadmap.md`. Code it builds on: `src/run.rs`, `src/cli.rs`, `src/mode.rs`, `src/probe/mod.rs`, `src/ui/app.rs`, `src/ui/screens/{welcome,locale}.rs`, `tests/common/`. Flux (read-only): `/home/adrao/Projects/flux-workspace/flux/install/install.sh`.

## Global Constraints

- Controller rulings that bind every task (they override task text where they conflict): (1) Wi-Fi reaches the installed system only through iwd's own profile files: the engine (already built, `src/engine/flux.rs`/`wifi`) reads `/var/lib/iwd/<name>.psk` for the connected SSID. Do NOT add `WifiSecret` or `SecretsInput.wifi`; drop every assertion on `secrets.wifi`; the Network screen only connects via iwd. (2) iwd profile names: plain name only when the SSID is `[A-Za-z0-9 _-]` (spaces allowed, per iwd.network(5) NAMING), else `=` + lowercase hex — reuse the engine's `iwd_file_name` instead of a second implementation. (4) `flux-iso-session` (Task 6) starts the installer with `--experimental-install` in both cage and console sessions — the ISO is where real installs happen; `--dry-run` from fw_cfg test mode still forces Simulation. (3) The engine plan already changed `src/run.rs`, `Outcome` and `SecretsInput`: read the current code and adapt this plan's edits to it.
- Repo `/home/adrao/Projects/flux-workspace/flux-iso`, branch `trunk`. Commit with `git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit ...`; no Co-Authored-By or any AI/Claude attribution in messages or files. Never push; the repo has no remote.
- Never run `sudo`, never install packages, never run `iso/build.sh` without `--prepare-only`, never run `mkarchiso`. Building the ISO (`cargo build --release && sudo ./iso/build.sh`) and running `iso/test-qemu.sh` against a real ISO are the user's steps; tasks verify everything else without root.
- Never modify `/home/adrao/Projects/flux-workspace/flux`. Pinned Flux commit: `778a63c415d8e07f5ff858e52f719762ec2bbce9` (trunk HEAD; includes `FLUX_COMPOSITORS`). Flux upstream URL: `https://github.com/oarpy/flux.git`.
- Rust tasks end green on `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`; every existing test stays green (snapshots unchanged unless the task says so). No new runtime crates. New user-facing strings go in `src/i18n.rs`, English and Spanish (Spanish in voseo, like the existing table).
- Shell tasks end green on `scripts/test-shell.sh` (Task 5): `bash -n` on every script, `shellcheck` when it is on `PATH` (it is not on this machine — skip silently), and every `*_test.sh`. Scripts start with `#!/usr/bin/env bash` and `set -euo pipefail`. Tests follow Flux's `install/tests/*_test.sh` style: `PASS`/`FAIL` counters, `assert_eq label expected actual`, a summary line `<name>: N passed, M failed`, exit non-zero on failure, `mktemp -d` + `trap` cleanup; external commands are stubbed by executables in a temp dir prepended to `PATH` that append their argv to a calls file.
- Secrets (Wi-Fi passphrase, user password, LUKS passphrase) never appear in a log, a marker file, a resume file, a command line (argv), a `Debug` output or an error message. The Wi-Fi passphrase reaches iwd only through its profile file (mode `0600`).
- Run dir on the ISO: `/run/flux-iso` (`ready`, `screen`, `resume.json`, `xkb.env`, `exit`, `session-ran`). Relaunch exit code: `75`.
- Fixed contract with the engine plan (do not implement the engine side): the engine copies `/usr/share/flux-iso/flux` to `/home/<user>/.cache/flux-installer` (owned by the user), installs `/usr/share/flux-iso/firstboot/flux-firstboot` to `/usr/local/bin/flux-firstboot` (0755) and `flux-firstboot.service` to `/etc/systemd/system/` and enables it, writes `/etc/flux-iso/firstboot.env` (0644; keys `FLUX_USER`, `FLUX_COMPOSITORS`, `FLUX_OPTIONAL_PKGS`), and writes the NetworkManager Wi-Fi profile from the connected network's iwd profile file `/var/lib/iwd/<name>.psk` (engine side, already built).

## Review Focus

- Wrong Wi-Fi passphrase → iwd refuses, the screen says why, the passphrase field is cleared for a retry, and the profile file written for that attempt is deleted (no stale wrong profile). (Task 3, Task 4)
- SSIDs with accents, spaces, quotes or a leading `=` → iwd profile file name hex-encoded as iwd expects, no shell or path injection, passphrase in no argv. (Task 3)
- No usable graphics (`nomodeset`, no DRM device, cage crashing) → the installer still comes up on the Linux console in 16 colours instead of a black screen; same for first boot. (Task 6, Task 7, Task 8 `console` case)
- `firstboot.env` with odd content (double/single quotes, `$(...)`, CRLF line ends, unknown or missing keys) → read literally, never sourced or evaluated; missing/invalid `FLUX_USER` → no session, a console message, service stays enabled. (Task 7)
- First boot interrupted (power cut, cage killed, no result file) → offered again next boot; only `done` and `discard` disable the service. (Task 7)

---

### Task 1: Live session plumbing in the binary

**Files:**
- Create: `src/live/mod.rs`, `tests/live_session.rs`
- Modify: `src/lib.rs` (`pub mod live;`), `src/cli.rs`, `src/run.rs`, `src/plan/mod.rs` (serde derives), `src/ui/app.rs`, `src/i18n.rs`, `tests/common/mod.rs` (`RecordingRunner`), `tests/cli_plans.rs`

**Interfaces:**
- Consumes: `probe::{Runner, SystemRunner}`, `plan::{Draft, StepId, PlanError}`, `App`, `Screen`, `Outcome`.
- Produces:
  - `live::Session { Cage, Console }` — `Session::parse(&str) -> Option<Session>` (`"cage"`, `"console"`), `Session::as_str(&self) -> &'static str`
  - consts `live::RUN_DIR = "/run/flux-iso"`, `live::EXIT_RELAUNCH: u8 = 75`, file names `READY_FILE = "ready"`, `SCREEN_FILE = "screen"`, `RESUME_FILE = "resume.json"`, `XKB_FILE = "xkb.env"`
  - `pub struct Live { pub session: Session, pub root: PathBuf, pub run_dir: PathBuf, pub runner: Box<dyn Runner>, pub pause: fn(Duration) }`; `Live::new(session, root, run_dir, runner) -> Live` (`pause = std::thread::sleep`); `Live::system(session) -> Live` (root `/`, `RUN_DIR`, `SystemRunner`); `Live::mark_ready(&self) -> io::Result<()>` writes `run_dir/ready` (`1\n`); `Live::mark_screen(&self, slug: &str) -> io::Result<()>` writes `run_dir/screen` (`<slug>\n`). Both create `run_dir` if missing and write via temp file + rename.
  - `#[derive(Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct Resume { pub version: u32 /* 1 */, pub draft: Draft, pub at: StepId, pub return_to_summary: bool, pub secrets_lost: bool }`; `Resume::save(&self, &Path) -> io::Result<()>` (mode `0600`); `Resume::load(&Path) -> Result<Resume, PlanError>` (version ≠ 1 → `PlanError::Version`)
  - `Draft` gains `Serialize, Deserialize` (`deny_unknown_fields`); `StepId` gains `Serialize, Deserialize` (`rename_all = "kebab-case"`)
  - `cli::Options` gains `live: Option<Session>` (`--live cage|console`; another value → `Err` naming `--live`) and `resume: Option<PathBuf>` (`--resume FILE`); `--plan` together with `--resume` → `Err("--plan and --resume cannot be used together")`. Add both to `USAGE`.
  - `Screen::slug(&self) -> String`: `welcome`, `leave`, `step-<kebab step>` (`step-distro` … `step-summary`), `disk-space`, `confirm-erase`
  - `Outcome::Relaunch`
  - `App` gains `pub live: Option<Live>`, `pub pending: Option<Outcome>`; `App::with_live(self, live: Live) -> App`; `App::resume(&mut self, r: Resume)` (draft, `lang_for(locale)`, `return_to_summary`, screen `Step(r.at)` via `go`, toast `toast_keyboard_retype` when `secrets_lost`); `App::relaunch(&mut self, at: StepId) -> Outcome` (saves `Resume` to `live.run_dir/resume.json` with `secrets_lost` = any `SecretsInput` text field non-empty, returns `Relaunch`; no live or save error → toast, `Continue`); `App::tick(&mut self) -> bool` (returns `false` here; Task 4 fills it). `App::handle` on `Screen::Step(_)` returns `self.pending.take().unwrap_or(Outcome::Continue)`.
  - `run.rs`: `build_app` loads `--resume` before probing (error → exit 2 with the path, like `--plan`), applies it, then deletes the file; with `opts.live` it attaches `Live::system`. Event loop: `draw` → `if app.tick() { continue }` → poll/handle. After the first successful draw call `mark_ready`; whenever `app.screen.slug()` differs from the last one written (initial screen included) call `mark_screen`; marker errors are ignored. `Outcome::Relaunch` → `ExitCode::from(75)` after restoring the terminal.
  - `tests/common::RecordingRunner { outputs: HashMap<String, Vec<String>>, failures: HashMap<String, String>, online: Rc<Cell<bool>>, online_after: Option<String>, calls: Rc<RefCell<Vec<String>>> }` — keys are `"program arg1 arg2…"`; every call is appended to `calls`; a key in `failures` returns `Err` with that stderr text; a key in `outputs` returns its outputs in order and repeats the last; when a successful call's key starts with `online_after`, `online` becomes true. `RecordingRunner::default()` exists.
  - Strings: `toast_keyboard_retype` — Es `Teclado cambiado: escribí de nuevo las contraseñas`, En `Keyboard changed: type the passwords again`.

- [ ] **Step 1: Write the failing tests.** `cli`: `--live cage` → `Some(Session::Cage)`; `--live x` → `Err` containing `--live`; `--resume r.json` → `Some("r.json")`; `--plan p --resume r` → `Err`. `live` unit tests (tempdir): `mark_ready` creates a missing `run_dir` and the file reads `1\n`; `mark_screen("step-disk")` then `mark_screen("summary")` leaves `summary\n`. `Resume`: round-trip equal; file mode `& 0o777 == 0o600`; JSON contains `"at": "timezone"` and no `password`; `"version": 2` → `Err(Version(2))`. `Screen::slug`: `Welcome` → `welcome`, `Step(StepId::Disk)` → `step-disk`, `DiskSpace` → `disk-space`, `Leave(..)` → `leave`. `tests/live_session.rs` (fixture inventory, Simulation, `Live::new(Session::Console, tmp, tmp/run, RecordingRunner)`): after choosing distro and locale, `app.relaunch(StepId::Timezone)` returns `Relaunch` and writes `resume.json`; a fresh `App` + `resume(Resume::load(..))` is on `Step(Timezone)` with an equal draft and no toast; with `secrets.password = "hunter2"` before relaunch → after resume the toast is `toast_keyboard_retype` and `resume.json` does not contain `hunter2`; an `App` without live → `relaunch` returns `Continue`. `tests/cli_plans.rs`: `--resume missing.json --root tests/fixtures/root --flux-dir tests/fixtures/flux` exits 2 with `missing.json` in stderr; `--live bogus` exits 2.
- [ ] **Step 2: Run** `cargo test` — Expected: FAIL (compile errors).
- [ ] **Step 3: Implement** `src/live/mod.rs`, the CLI flags, serde derives, `Screen::slug`, `Outcome::Relaunch`, the `App` additions, `RecordingRunner`, and the `run.rs` changes. `run.rs` is the only caller of `Live::system`; `finish` maps `Relaunch` to 75.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS, existing snapshots unchanged.
- [ ] **Step 5: Commit** `feat(live): live session flags, markers and resume`.

### Task 2: Live keymap (loadkeys and XKB relaunch)

**Files:**
- Create: `src/live/keymap.rs`, `tests/fixtures/root/usr/share/systemd/kbd-model-map`
- Modify: `src/live/mod.rs`, `src/ui/screens/locale.rs`, `src/i18n.rs`, `tests/live_session.rs`

**Interfaces:**
- Consumes: `Live`, `App::relaunch`, `App::pending`, `RecordingRunner`.
- Produces:
  - `live::keymap::Xkb { pub layout: String, pub model: String, pub variant: String, pub options: String }`; `xkb_for(kbd_model_map: &str, keymap: &str) -> Option<Xkb>` — whitespace-separated columns `console xlayout xmodel xvariant xoptions [languages]`, `#` lines skipped, `-` means empty, first exact match on column 1; `None` when any value has a character outside `[A-Za-z0-9_,:()+.-]`. `Xkb::env(&self) -> String` = `XKB_DEFAULT_LAYOUT=<l>\nXKB_DEFAULT_MODEL=<m>\nXKB_DEFAULT_VARIANT=<v>\nXKB_DEFAULT_OPTIONS=<o>\n`.
  - `enum KeymapApplied { Unchanged, Relaunch, Failed(String) }`; `Live::apply_keymap(&self, keymap: &str, env: &dyn Fn(&str) -> Option<String>) -> KeymapApplied`: always runs `loadkeys <keymap>` through the runner (on `Console` an error → `Failed(stderr)`; on `Cage` the error is ignored — the VT is hidden). On `Cage`: read `{root}/usr/share/systemd/kbd-model-map`; no match → `Failed("no graphical layout for <keymap>")`; the four `XKB_DEFAULT_*` from `env` (missing = `""`) equal to the match → `Unchanged`; else write `{run_dir}/xkb.env` (mode `0644`) and return `Relaunch`.
  - Locale screen: when Enter picks the keymap and `app.live` is `Some`, call `apply_keymap(.., &|k| std::env::var(k).ok())` after setting `draft.keymap`; `at` = `Summary` if `return_to_summary` else `Timezone`; `Relaunch` → `app.pending = Some(app.relaunch(at))`; `Failed(msg)` → toast `toast_keymap_failed` + msg and advance as usual; `Unchanged` → advance. Without live nothing changes.
  - Strings: `toast_keymap_failed` — Es `No se pudo aplicar el teclado: `, En `Could not apply the keyboard: `.

- [ ] **Step 1: Write the fixture** — copy the header comment and the `us`, `es`, `la-latin1`, `de-latin1` lines verbatim (tabs and 6th column included) from `/usr/share/systemd/kbd-model-map`.
- [ ] **Step 2: Write the failing tests.** `xkb_for` on the fixture: `la-latin1` → `latam`/`pc105`/``/`terminate:ctrl_alt_bksp`; `us` → `us`/`pc105+inet`; `zz` → `None`; a 5-column line parses the same as a 6-column one; a line whose layout is `us;rm` → `None`. `Xkb::env` exact text for `la-latin1`. `apply_keymap` (tempdir root with the fixture, `RecordingRunner`): `Console` → `calls == ["loadkeys la-latin1"]`, `Unchanged`, no `xkb.env`; `Console` with a `failures` entry for `loadkeys la-latin1` → `Failed`; `Cage` with env layout `us` → `Relaunch` and `xkb.env` equals `Xkb::env`; `Cage` with env already matching → `Unchanged`. `tests/live_session.rs`: live `Cage` + walk to Locale, pick `es_AR` and `la-latin1` → that last `press` returns `Outcome::Relaunch`, `resume.json` has `at == Timezone`; live `Console` → `Continue`, screen `Step(Timezone)`, call `loadkeys la-latin1` recorded; no live → no calls (existing `wizard_start` stays green).
- [ ] **Step 3: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 4: Implement** `keymap.rs`, `Live::apply_keymap`, the locale hook.
- [ ] **Step 5: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 6: Commit** `feat(live): apply the chosen keymap on the live system`.

### Task 3: Wi-Fi through iwd

**Files:**
- Create: `src/live/wifi.rs`, `tests/fixtures/iwd/objects.json`, `tests/fixtures/iwd/objects-known.json`, `tests/fixtures/iwd/objects-no-station.json`, `tests/fixtures/iwd/ordered.json`, `tests/live_wifi.rs`
- Modify: `src/live/mod.rs`, `src/plan/mod.rs` (`WifiSecret`, `SecretsInput.wifi`), `src/plan/validate.rs` (test helper gets `..Default::default()`)

**Interfaces:**
- Consumes: `Live` (`runner`, `root`, `pause`), `RecordingRunner`.
- Produces:
  - `plan::WifiSecret { pub ssid: String, pub passphrase: Option<String> }` (`None` = open network; `Clone`, `PartialEq`; `Debug` prints the SSID and `<hidden>`); `SecretsInput` gains `pub wifi: Option<WifiSecret>` (its `Debug` keeps hiding everything). This is what the engine reads from `Outcome::Install` to write the NetworkManager profile.
  - `wifi::Security { Open, Psk, Enterprise, Other }` from iwd `Type` `open` / `psk` / `8021x` / anything else
  - `wifi::Station { pub path: String, pub device: String, pub scanning: bool }`, `wifi::Network { pub path: String, pub ssid: String, pub security: Security, pub bars: u8, pub connected: bool, pub known: bool }`
  - `wifi::parse_stations(objects_json: &str) -> Result<Vec<Station>, String>` — objects having `net.connman.iwd.Station`; `device` = the same object's `net.connman.iwd.Device.Name`
  - `wifi::parse_networks(objects_json: &str, ordered_json: &str, station: &str) -> Result<Vec<Network>, String>` — order of `GetOrderedNetworks` (strongest first); networks absent from it dropped; `bars` from signal (dBm × 100): `≥ -6000` → 4, `≥ -6700` → 3, `≥ -7500` → 2, else 1; `known` = property `KnownNetwork` present
  - `wifi::iwd_profile_name(ssid: &str, security: Security) -> String` — SSID made only of `[A-Za-z0-9 _-]` → `<ssid>.psk` / `<ssid>.open`; otherwise `=` + lowercase hex of the UTF-8 bytes + extension
  - `wifi::valid_passphrase(&str) -> bool` — 8–63 chars, each in `0x20..=0x7e`
  - `wifi::ConnectError { Failed(String), NoInternet, Unsupported }`
  - `busctl` argument lists (consts or fns; all through `live.runner`): objects `busctl --json=short call net.connman.iwd / org.freedesktop.DBus.ObjectManager GetManagedObjects`; ordered `busctl --json=short call net.connman.iwd <station> net.connman.iwd.Station GetOrderedNetworks`; scan `busctl call net.connman.iwd <station> net.connman.iwd.Station Scan`; connect `busctl --timeout=30 call net.connman.iwd <network> net.connman.iwd.Network Connect`
  - `Live::wifi_scan(&self) -> Result<(Option<Station>, Vec<Network>), String>` — no station → `Ok((None, vec![]))`; Scan (its error ignored); re-read objects while the station is `scanning`, at most 8 times with `pause(500 ms)`; then networks
  - `Live::wifi_connect(&self, net: &Network, passphrase: Option<&str>) -> Result<(), ConnectError>` — `Enterprise`/`Other` → `Unsupported`. `Psk`: write `{root}/var/lib/iwd/<profile>` (dir `0700`, file `0600`, content `[Security]\nPassphrase=<p>\n`), then re-read objects until this network is `known` (at most 10 × `pause(200 ms)`). Connect; on error remove the file if this call created it and return `Failed(stderr trimmed, "Call failed: " prefix removed)`. Then `runner.online()` up to 5 times with `pause(1 s)` between → `NoInternet` if never. `Open`: no file.

- [ ] **Step 1: Write the fixtures** by hand in `busctl --json=short` shape — variants are `{"type": "...", "data": ...}`, out-args in a top-level `"data": [ ... ]`. `objects.json`: device `wlan0` + station at `/net/connman/iwd/0/4` (`Scanning` false), networks `Casa` (psk), `Café 5G` (psk), `Cafe Libre` (open), `Uni` (8021x), each with `Name`, `Type`, `Connected`, `Device`. `objects-known.json`: same with `KnownNetwork` on `Casa` and `Café 5G`. `objects-no-station.json`: no Station/Device objects. `ordered.json` (`a(on)`): `Casa -5400`, `Café 5G -6500`, `Cafe Libre -7200`, `Uni -8000`.
- [ ] **Step 2: Write the failing tests.** Unit: `parse_stations` → one, device `wlan0`; no-station fixture → empty. `parse_networks` → ssids in order `Casa, Café 5G, Cafe Libre, Uni`, bars `4, 3, 2, 1`, `Uni` is `Enterprise`. `iwd_profile_name("Casa", Psk) == "Casa.psk"`, `("Café 5G", Psk) == "=436166c3a9203547.psk"`, `("Cafe Libre", Open) == "Cafe Libre.open"`, `("=x", Psk)` starts with `=3d`. `valid_passphrase`: `"1234567"` false, `"12345678"` true, 63 chars true, 64 false, `"contraseña1"` false. `format!("{:?}", WifiSecret{ssid:"Casa".into(), passphrase:Some("hunter22".into())})` lacks `hunter22`. `tests/live_wifi.rs` (tempdir root, `pause` no-op): connect `Casa` with `hunter22` (objects outputs `[objects.json, objects-known.json]`, `online_after` = the Connect key) → `Ok`, file `var/lib/iwd/Casa.psk` is `[Security]\nPassphrase=hunter22\n` with mode `0600`, dir mode `0700`, no recorded call contains `hunter22`; Connect in `failures` with `Call failed: Operation failed` → `Err(Failed("Operation failed"))` and the file is gone; online never true → `Err(NoInternet)`; open network → no file; `Uni` → `Unsupported`; `wifi_scan` on no-station → `(None, [])` and no Scan call.
- [ ] **Step 3: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 4: Implement** `wifi.rs` (parse with `serde_json::Value`), `WifiSecret`, the `Live` methods.
- [ ] **Step 5: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 6: Commit** `feat(live): Wi-Fi scan and connect through iwd`.

### Task 4: Network screen

**Files:**
- Create: `src/ui/screens/network.rs`, `tests/wizard_network.rs`
- Modify: `src/ui/screens/mod.rs`, `src/ui/screens/welcome.rs`, `src/ui/app.rs`, `src/i18n.rs`

**Interfaces:**
- Consumes: `Live::{wifi_scan, wifi_connect}`, `wifi::{Network, Station, Security, valid_passphrase, ConnectError}`, `WifiSecret`, `App::tick`, `RadioList`/`TextInput { masked: true }`, `RecordingRunner`, Task 3 fixtures.
- Produces:
  - `Screen::Network` (slug `network`); `network::State { pub phase: Phase, pub station: Option<Station>, pub networks: Vec<Network>, pub cursor: usize, pub passphrase: String, pub error: Option<String> }`; `network::Phase { Scanning, List, Passphrase, Connecting, NoAdapter, Unavailable }`; `network::enter(app)` (phase `Scanning` with live, `Unavailable` without), `network::handle(app, key)`, `network::tick(app) -> bool`, `network::draw(..)`.
  - Welcome Enter: `inv.online` → `go(Distro)` as today; offline → `network::enter` + `Screen::Network`. `App::new` with a loaded plan while offline in `Mode::Real` stays on Welcome (like the UEFI rule).
  - `App::tick`: on `Screen::Network` → `network::tick`; else `false`. `App::typing` is true in phase `Passphrase`.
  - Flow. `Scanning` --tick--> `List` (or `NoAdapter` when no station or scan error, error text kept). `List`: ↑↓; Enter on `Open` → `Connecting`, on `Psk` → `Passphrase`, on `Enterprise`/`Other` → toast `net_unsupported`; `r` → `live.runner.online()` true → leave as online, else back to `Scanning`; `c` → in Simulation leave without network, in Real toast `toast_need_network`; Esc → Welcome. `Passphrase`: typing/Backspace; Enter with `!valid_passphrase` → `error = net_pass_rule`; valid → `Connecting`; Esc → `List` (passphrase cleared). `Connecting` --tick--> Real: `wifi_connect`; `Ok` → `inv.online = true`, `secrets.wifi = Some(WifiSecret { ssid, passphrase })`, leave; `Err` → back to `Passphrase` (psk) or `List` (open), passphrase cleared, `error` = `net_failed` + reason / `net_no_internet`. Simulation: no connect, no file; set `secrets.wifi`, toast `toast_sim_no_connect`, leave. "Leave" = `go(Summary)` when `draft.missing()` is empty, else `go(Distro)`.
  - Layout: header (subtitle `◆ <net_step>`), progress bar at 0, no step rail; content 72 columns centred: title, sub, list rows `▌ ◉ <ssid>  <bars>  <security>` with bars `▂▄▆█` (first `bars` glyphs cyan, rest dim), `✓` on the connected row, `Enterprise` rows dim with `net_unsupported`; `error` in danger under the list or input; key bar `↑↓ elegir · Enter conectar · r buscar de nuevo · Esc atrás` (+ `c seguir sin red` in Simulation).
  - Strings (Es / En): `net_step` `Red` / `Network`; `net_title` `Conectate a una red Wi-Fi` / `Connect to a Wi-Fi network`; `net_sub` `Sin internet no se puede instalar. Si enchufás un cable, apretá r.` / `Installing needs internet. If you plug in a cable, press r.`; `net_scanning` `Buscando redes…` / `Looking for networks…`; `net_no_adapter` `No hay adaptador Wi-Fi. Enchufá un cable y apretá r.` / `No Wi-Fi adapter. Plug in a cable and press r.`; `net_unavailable` `La Wi-Fi se configura solo desde la ISO.` / `Wi-Fi can only be set up from the live ISO.`; `net_pass_prompt` `Clave de {}` / `Password for {}`; `net_pass_rule` `La clave tiene de 8 a 63 caracteres ASCII` / `The password has 8 to 63 ASCII characters`; `net_connecting` `Conectando a {}…` / `Connecting to {}…`; `net_failed` `No se pudo conectar: ` / `Could not connect: `; `net_no_internet` `Conectado, pero sin internet` / `Connected, but no internet`; `net_unsupported` `no soportada` / `not supported`; `toast_need_network` `Hace falta internet para instalar` / `Installing needs internet`; `toast_sim_no_connect` `Simulación: no se conecta` / `Simulation: not connecting`; keys `key_connect` `conectar` / `connect`, `key_rescan` `buscar de nuevo` / `rescan`, `key_offline` `seguir sin red` / `continue offline`.

- [ ] **Step 1: Write the failing tests** (`tests/wizard_network.rs`: fixture inventory with `online = false`, Spanish, live `Cage` over a tempdir root with `RecordingRunner` serving the Task 3 fixtures, `pause` no-op):
  - online inventory: Welcome `enter` → `Step(Distro)` (unchanged behaviour).
  - offline: `enter` → `Screen::Network`, phase `Scanning`; `app.tick()` → `List`, rows in order `Casa, Café 5G, Cafe Libre, Uni`.
  - `enter` on `Casa` → `Passphrase`; type `corta enter` → error `net_pass_rule`, no Connect call; `bs`×5 + `hunter22 enter` → `Connecting`; snapshot at 100×30 shows `Conectando a Casa…`; in `Mode::Real` `tick()` → `Step(Distro)`, `inv.online`, `secrets.wifi == Some(WifiSecret{ssid:"Casa", passphrase:Some("hunter22")})`, `var/lib/iwd/Casa.psk` exists, no call contains `hunter22`.
  - Real, Connect failing → back to `Passphrase`, passphrase empty, error starts with `No se pudo conectar: `, file removed.
  - Simulation: same walk → no `Casa.psk`, no Connect call, toast `toast_sim_no_connect`, `Step(Distro)`, `secrets.wifi` set. `c` in Simulation → `Step(Distro)`; `c` in Real → toast `toast_need_network`, still `Network`.
  - `down down down enter` on `Uni` → toast `net_unsupported`.
  - no-station fixture → `NoAdapter`; set `online` true, `r` → `Step(Distro)`.
  - no live (dev run) → phase `Unavailable`, text `net_unavailable`.
  - Esc in `List` → Welcome; Esc in `Passphrase` → `List`.
  - Loaded complete plan, Simulation, offline, Wi-Fi connected → `Step(Summary)`; in Real a loaded plan offline starts on Welcome.
  - `Screen::Network.slug() == "network"`; pasting into the passphrase works and drops newlines.
  - Snapshots at 100×30 of `List` and `Passphrase` (dots, not the text).
- [ ] **Step 2: Run** `cargo test --test wizard_network` — Expected: FAIL.
- [ ] **Step 3: Implement** `network.rs`, the Welcome branch, `App::tick`/`typing`/draw dispatch, strings.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`, review the two new snapshots — Expected: PASS, no other snapshot changed.
- [ ] **Step 5: Commit** `feat(ui): network step before the wizard when offline`.

### Task 5: ISO profile overlay, build script and shell test runner

**Files:**
- Create: `iso/flux-commit`, `iso/build.sh`, `iso/profile/packages.extra`, `iso/profile/profiledef.append.sh`, `iso/tests/build_test.sh`, `iso/tests/fixtures/releng/{profiledef.sh,packages.x86_64,airootfs/root/.zlogin}`, `iso/tests/fixtures/overlay-append/airootfs/root/.zlogin.append`, `scripts/test-shell.sh`
- Modify: `.gitignore` (`/iso/work/`, `/iso/out/`)

**Interfaces:**
- Consumes: `target/release/flux-iso` (`--version` prints `flux-iso <version>`), `firstboot/flux-firstboot` and `firstboot/flux-firstboot.service` (Task 7; until then the test creates stand-ins).
- Produces:
  - `iso/flux-commit`: the single line `778a63c415d8e07f5ff858e52f719762ec2bbce9`.
  - `iso/build.sh [--prepare-only] [--releng DIR] [--overlay DIR] [--flux-src SRC] [--flux-commit SHA] [--binary FILE] [--firstboot DIR] [--work DIR] [--out DIR] [-h|--help]` — defaults `/usr/share/archiso/configs/releng`, `iso/profile`, `https://github.com/oarpy/flux.git`, contents of `iso/flux-commit`, `target/release/flux-iso`, `firstboot`, `iso/work`, `iso/out` (repo-relative paths resolved from the script's location). Exit 2 on usage errors, 1 on failures, every failure a one-line `build.sh: <reason>` on stderr. Order:
    1. Without `--prepare-only`: EUID ≠ 0 → `needs root (run: sudo ./iso/build.sh)`; no `mkarchiso` → `archiso is not installed`. Checked before touching anything.
    2. Commit must match `^[0-9a-f]{40}$`; binary must exist and its `--version` start with `flux-iso `, else `build the binary first: cargo build --release`.
    3. `$work/profile` = fresh `cp -a` of releng. Overlay `airootfs/`: each file copied to the same relative path, except `X.append`, appended to `X` (created if missing). Each non-blank, non-`#` line of `packages.extra` appended to `packages.x86_64` unless already an exact line there. `profiledef.append.sh` appended to `profiledef.sh`.
    4. Binary → `airootfs/usr/local/bin/flux-iso`; `<firstboot>/flux-firstboot` and `<firstboot>/flux-firstboot.service` (missing → `build.sh: missing <path>`) → `airootfs/usr/share/flux-iso/firstboot/`.
    5. `git clone --quiet --no-checkout SRC airootfs/usr/share/flux-iso/flux`; `checkout --quiet --detach SHA`; `rev-parse HEAD` ≠ SHA (or checkout failed) → `Flux clone is at <head>, iso/flux-commit says <sha>`; `remote set-url origin https://github.com/oarpy/flux.git`; `status --porcelain` must be empty.
    6. mkarchiso copies airootfs without modes, so for every `git ls-files -s` entry with mode `100755` append `file_permissions["/usr/share/flux-iso/flux/<path>"]="0:0:755"` to `profiledef.sh`.
    7. `--prepare-only` stops here and prints `$work/profile`. Else `mkarchiso -v -w "$work/mkarchiso" -o "$out" "$work/profile"`, then write `<iso>.sha256` next to the ISO (`sha256sum` run inside `$out`, so the file has the bare name) and print the ISO path.
  - `iso/profile/packages.extra`: `cage`, `foot`, `ttf-iosevka-nerd`, `terminus-font`, `pciutils`, `iwd`.
  - `iso/profile/profiledef.append.sh`: `iso_name="flux-iso"`, `iso_label="FLUX_ISO_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"`, `iso_publisher="Flux <https://github.com/oarpy/flux-iso>"`, `iso_application="Flux installer (Arch Linux / CachyOS)"`, and `file_permissions` `0:0:755` for `/usr/local/bin/flux-iso`, `/usr/local/bin/flux-iso-session`, `/usr/share/flux-iso/firstboot/flux-firstboot`. Releng's boot modes and boot entries stay as they are.
  - `scripts/test-shell.sh`: `bash -n` on `iso/build.sh`, `iso/test-qemu.sh`, `scripts/*.sh`, `iso/profile/airootfs/usr/local/bin/*`, `firstboot/flux-firstboot`, `iso/tests/*.sh`, `firstboot/tests/*.sh` (whichever exist); `shellcheck` on the same when on `PATH`; then runs each `iso/tests/*_test.sh` and `firstboot/tests/*_test.sh`; prints a summary, exit non-zero if anything failed.

- [ ] **Step 1: Write the fixtures** — fake releng: `profiledef.sh` with `iso_name="archlinux"` and `declare -A file_permissions=(["/etc/shadow"]="0:0:400")`, `packages.x86_64` with `base`, `iwd`, `linux`, `airootfs/root/.zlogin` with `~/.automated_script.sh`. `overlay-append/airootfs/root/.zlogin.append` with one line `echo appended`.
- [ ] **Step 2: Write the failing test** `iso/tests/build_test.sh` (all with `--prepare-only`, `--work` in a tempdir, a fake binary script printing `flux-iso 0.1.0`, stand-in firstboot files in a tempdir passed with `--firstboot`, a fake Flux repo made with `git init` + two commits containing an executable `install/install.sh` and a plain `README`):
  - `iso/flux-commit` content matches the Global Constraints SHA.
  - happy path with `--flux-commit <second commit>`: exit 0; `packages.x86_64` has `iwd` once and contains `cage`, `foot`, `ttf-iosevka-nerd`; `bash -c 'source profiledef.sh; echo $iso_name'` → `flux-iso`, and its `file_permissions` has `/usr/local/bin/flux-iso`, `/usr/share/flux-iso/flux/install/install.sh` and still `/etc/shadow`; `airootfs/usr/local/bin/flux-iso` exists; `git -C …/flux rev-parse HEAD` is the commit; its origin URL is `https://github.com/oarpy/flux.git`; it has a `.git`.
  - `--overlay iso/tests/fixtures/overlay-append` → `.zlogin` is the releng line followed by `echo appended`, and no `.zlogin.append` in the profile.
  - commit not in the repo → exit 1, stderr names it.
  - `--flux-commit abc` → exit 1 before cloning.
  - missing binary → exit 1, stderr contains `cargo build --release`.
  - without `--prepare-only` as a normal user → exit 1, stderr contains `needs root`, `--work` dir not created.
  - unknown flag → exit 2.
- [ ] **Step 3: Run** `bash iso/tests/build_test.sh` — Expected: FAIL.
- [ ] **Step 4: Implement** `iso/build.sh`, the overlay files, `scripts/test-shell.sh`, `.gitignore`.
- [ ] **Step 5: Run** `scripts/test-shell.sh` — Expected: PASS. Also `bash iso/build.sh --prepare-only --releng iso/tests/fixtures/releng --flux-src /home/adrao/Projects/flux-workspace/flux --work "$(mktemp -d)"` after `cargo build --release` — Expected: prints the profile path; the clone is at the pinned SHA.
- [ ] **Step 6: Commit** `feat(iso): archiso overlay on releng and build script`.

### Task 6: Live session launcher

**Files:**
- Create: `iso/profile/airootfs/usr/local/bin/flux-iso-session`, `iso/profile/airootfs/root/.zlogin.append`, `iso/profile/airootfs/etc/xdg/foot/foot.ini`, `iso/tests/session_test.sh`

**Interfaces:**
- Consumes: `flux-iso --live cage|console [--dry-run] [--resume FILE]`, exit code 75, `/run/flux-iso/{ready,screen,resume.json,xkb.env}` (Tasks 1–2); `build.sh` overlay rules (Task 5).
- Produces:
  - `flux-iso-session` (root, tty1). `ROOT=${FLUX_ISO_ROOT:-}` prefixes every path (`$ROOT/run/flux-iso`, `$ROOT/dev/dri`, `$ROOT/proc/cmdline`, `$ROOT/sys/firmware/qemu_fw_cfg/...`, `$ROOT/dev/ttyS0`); commands `cage`, `foot`, `flux-iso`, `setfont`, `modprobe` come from `PATH`.
    - Test mode: `modprobe qemu_fw_cfg` (errors ignored), then the file `$ROOT/sys/firmware/qemu_fw_cfg/by_name/opt/org.oarpy.flux-iso/test/raw` containing `1` → add `--dry-run` to the installer args and write markers `FLUX-ISO-TEST <text>` as lines to `$ROOT/dev/ttyS0`: `session=cage|console`, `ready` (once, when `run/flux-iso/ready` appears), `screen=<slug>` (each change of `run/flux-iso/screen`, from a background watcher polling every 0.5 s, killed on exit), `exit=<code>`. Outside test mode nothing is written to `ttyS0`.
    - Graphics = some `$ROOT/dev/dri/card*` exists and `$ROOT/proc/cmdline` has no `nomodeset` word.
    - Loop: graphics → remove `ready` and `exit`, export only `XKB_DEFAULT_LAYOUT|MODEL|VARIANT|OPTIONS` read from `run/flux-iso/xkb.env` with `IFS='=' read -r` (never sourced; other keys ignored), run `cage -s -- foot -- <self> --inner <args>`; if `ready` never appeared, write marker `cage-failed`, switch to console and repeat this round. Console → `setfont ter-v20n` (errors ignored), `TERM=linux flux-iso <args>`. Code: `run/flux-iso/exit` (cage) or `$?` (console). Code 75 → args get exactly one `--resume $ROOT/run/flux-iso/resume.json` and loop again; any other code → stop.
    - `--inner ARGS…` (inside foot): run `flux-iso ARGS…`, write its code to `run/flux-iso/exit`, exit with it.
    - Base args: `--live cage` or `--live console` per round. At the end print, in English then Spanish: `The installer closed. Type flux-iso-session to open it again.` / `El instalador se cerró. Escribí flux-iso-session para abrirlo de nuevo.`
  - `.zlogin.append`: `if [[ $(tty) == /dev/tty1 && ! -e /run/flux-iso/session-ran ]]; then mkdir -p /run/flux-iso && touch /run/flux-iso/session-ran && /usr/local/bin/flux-iso-session; fi` (runs once per boot; later logins get the plain shell).
  - `foot.ini`: `[main]` `font=Iosevka Nerd Font Mono:size=13`, `pad=8x8`. No colour section (the installer paints its own).

- [ ] **Step 1: Write the failing test** `iso/tests/session_test.sh` (fake root tempdir, stubs logging argv + `XKB_*` + `TERM` to a calls file; the `cage` stub execs what follows `--`, the `foot` stub execs what follows `--`; the `flux-iso` stub writes `ready` and `screen` (`welcome`) into the run dir and exits with the next code from a queue file, default 0; a `cage-broken` variant exits 1 without running anything):
  - `dev/dri/card0` present → one `flux-iso` call with `--live cage`, through `cage -s -- foot --`.
  - no `dev/dri` → `setfont ter-v20n` called, `flux-iso --live console`, `TERM=linux`.
  - `dev/dri/card0` + `proc/cmdline` with `quiet nomodeset` → console.
  - broken cage → then `flux-iso --live console` exactly once.
  - codes `75` then `0`, with `xkb.env` = `XKB_DEFAULT_LAYOUT=latam` → second call has `--resume <root>/run/flux-iso/resume.json` once and `XKB_DEFAULT_LAYOUT=latam`; codes `75 75 0` → third call still has a single `--resume`.
  - `xkb.env` with `XKB_DEFAULT_LAYOUT=$(touch <root>/pwned)` and `EVIL=1` → no `pwned` file, `EVIL` not in the stub's environment.
  - fw_cfg file with `1` → args contain `--dry-run`; `dev/ttyS0` contains `FLUX-ISO-TEST session=cage`, `FLUX-ISO-TEST ready`, `FLUX-ISO-TEST screen=welcome`, `FLUX-ISO-TEST exit=0`. Without it → no `--dry-run`, `dev/ttyS0` absent.
  - `.zlogin.append` mentions `/dev/tty1` and `session-ran`; `foot.ini` sets `font=`.
- [ ] **Step 2: Run** `bash iso/tests/session_test.sh` — Expected: FAIL.
- [ ] **Step 3: Implement** the three files.
- [ ] **Step 4: Run** `scripts/test-shell.sh` — Expected: PASS (Task 5's build test still passes and now copies these files).
- [ ] **Step 5: Commit** `feat(iso): start the installer in cage and foot, console fallback`.

### Task 7: First boot service

**Files:**
- Create: `firstboot/flux-firstboot`, `firstboot/flux-firstboot.service`, `firstboot/tests/firstboot_test.sh`

**Interfaces:**
- Consumes: the engine contract in Global Constraints; Flux `install.sh` (refuses root, reads `FLUX_COMPOSITORS` and `FLUX_OPTIONAL_PKGS`, uses sudo itself).
- Produces:
  - `flux-firstboot.service`: `[Unit] Description=Flux first boot`, `ConditionPathExists=/etc/flux-iso/firstboot.env`, `After=systemd-user-sessions.service systemd-logind.service NetworkManager.service`, `Before=getty@tty1.service display-manager.service`; `[Service] Type=oneshot`, `ExecStart=/usr/local/bin/flux-firstboot --boot`, `TimeoutStartSec=infinity`, `StandardOutput=journal+console`; `[Install] WantedBy=multi-user.target`.
  - `flux-firstboot` (bash). `ROOT=${FLUX_FIRSTBOOT_ROOT:-}` prefixes `/etc`, `/var/lib`, `/dev/dri`, `/proc/cmdline`, and the home from `getent`. Commands via `PATH`: `id`, `getent`, `systemctl`, `systemd-run`, `curl`, `nm-online`, `nmtui`, `sudo`, `bash`.
    - Env file `$ROOT/etc/flux-iso/firstboot.env`, read line by line, never sourced: strip `\r`; skip blank and `#` lines; `KEY=value`, value optionally wrapped in one pair of `"…"` or `'…'`, taken literally; only the three keys kept.
    - State `$ROOT/var/lib/flux-iso/firstboot.state` (`done` | `discarded`). Result `<home>/.local/state/flux-firstboot/result` (`done` | `later` | `discard`), written by the user side, read by root. Console message `$ROOT/etc/issue.d/flux-firstboot.issue`, in English and Spanish, saying Flux is not installed and to run `flux-firstboot` after logging in (plus the reason when there is one).
    - `--boot` (root): no env file → exit 0. State present → `systemctl disable flux-firstboot.service`, exit 0. `FLUX_USER` must match `^[a-z_][a-z0-9_-]{0,31}$`, exist (`id -u`), have a home (`getent passwd`, field 6) containing `.cache/flux-installer/install/install.sh`; otherwise write the issue file with the reason, exit 0, stay enabled. Remove the old result. UI = cage when `$ROOT/dev/dri/card*` exists and no `nomodeset` in `proc/cmdline`, else console. XKB from `$ROOT/etc/X11/xorg.conf.d/00-keyboard.conf` (`Option "XkbLayout|XkbModel|XkbVariant|XkbOptions" "<v>"`) passed as `-p Environment=XKB_DEFAULT_*=<v>`. Run `systemd-run --wait --collect --quiet --unit=flux-firstboot-session -p User=<user> -p PAMName=login -p TTYPath=/dev/tty1 -p TTYReset=yes -p TTYVHangup=yes -p StandardInput=tty -p StandardOutput=tty -p WorkingDirectory=<home> [-p Environment=…] <cmd>`, `<cmd>` = `/usr/bin/cage -s -- /usr/bin/foot -- /usr/local/bin/flux-firstboot --run` or `/usr/local/bin/flux-firstboot --run`. Cage round with no result file → one more round in console. Result `done` → disable, state `done`, remove the issue file, `systemctl start --no-block display-manager.service` if `$ROOT/etc/systemd/system/display-manager.service` exists. `discard` → disable, state `discarded`, write the issue file. `later` or nothing → leave enabled. Always exit 0.
    - `--run` (user, in foot or on tty1): `id -u` = 0 → refuse, exit 1. Header line. Online = `curl -fsS --max-time 5 -o /dev/null https://archlinux.org`; offline → `nm-online -q -t 20` then re-check; still offline → message, `nmtui`, re-check; still offline → menu. Online → `FLUX_COMPOSITORS=<c> FLUX_OPTIONAL_PKGS=<p> bash <home>/.cache/flux-installer/install/install.sh`. Exit 0 → result `done`, short success line, exit 0. Failure or still offline → menu read from stdin with `read -r`: `r` retry (back to the online check), `l` later → result `later`, `d` then a `y` confirmation → result `discard`. Prompt text in English and Spanish.
    - No argument (user runs it by hand later): same as `--run`; on `done` also `sudo systemctl disable flux-firstboot.service`, `sudo rm -f /etc/issue.d/flux-firstboot.issue`, and `sudo` write state `done`.

- [ ] **Step 1: Write the failing test** `firstboot/tests/firstboot_test.sh` (fake root with `etc/flux-iso/firstboot.env` = `FLUX_USER=ana` / `FLUX_COMPOSITORS="niri"` / `FLUX_OPTIONAL_PKGS='zen-browser-bin glab'`, `home/ana/.cache/flux-installer/install/install.sh` stub that writes its `FLUX_*` env and `$#` to a file and exits with a queued code; stubs `id` (`-u` → 1000 unless told 0), `getent` (`ana:x:1000:1000::<root>/home/ana:/bin/bash`), `systemctl`, `curl`, `nm-online`, `nmtui`, `sudo` (runs the rest, logged), and a `systemd-run` stub that logs argv and writes the queued result into the result file):
  - parser: CRLF lines, comments, `FLUX_USER="$(touch <root>/pwned)"` → literal value (user invalid), no `pwned` file; unknown key ignored.
  - `--boot`, no env file → no `systemd-run` call.
  - `--boot`, state `done` → `systemctl disable flux-firstboot.service`, no `systemd-run`.
  - `--boot`, `dev/dri/card0`, result `done` → `systemd-run` argv has `User=ana`, `PAMName=login`, `TTYPath=/dev/tty1`, `/usr/bin/cage -s -- /usr/bin/foot -- /usr/local/bin/flux-firstboot --run`; then `systemctl disable flux-firstboot.service`; state `done`; no issue file.
  - `--boot` without `dev/dri` → `systemd-run` without `cage`.
  - `--boot`, first round writes nothing, second `later` → two `systemd-run` calls, second without `cage`; no `disable`.
  - `--boot`, result `discard` → `disable`, state `discarded`, issue file contains `flux-firstboot`.
  - `--boot` with `etc/X11/xorg.conf.d/00-keyboard.conf` layout `latam` → `Environment=XKB_DEFAULT_LAYOUT=latam`.
  - `--boot` with `FLUX_USER=root;rm` or a missing `install.sh` → no `systemd-run`, issue file names the reason, no `disable`.
  - `--boot` with `display-manager.service` present and result `done` → `systemctl start --no-block display-manager.service`.
  - `--run` online → install stub saw `FLUX_COMPOSITORS=niri`, `FLUX_OPTIONAL_PKGS=zen-browser-bin glab`, no arguments; result `done`.
  - `--run` offline until `nmtui` runs (the `nmtui` stub flips a flag `curl` reads) → `nmtui` once, then install ran.
  - `--run`, install exits 1 then 0, stdin `r` → install ran twice, result `done`; stdin `l` → `later`; stdin `d` `y` → `discard`; stdin `d` `n` `l` → `later`.
  - `--run` with `id -u` 0 → exit 1, install not run.
  - no argument, success → `sudo systemctl disable flux-firstboot.service` logged.
  - unit file has `Type=oneshot`, `ExecStart=/usr/local/bin/flux-firstboot --boot`, `ConditionPathExists=/etc/flux-iso/firstboot.env`, `Before=` with `getty@tty1.service`, `WantedBy=multi-user.target`.
- [ ] **Step 2: Run** `bash firstboot/tests/firstboot_test.sh` — Expected: FAIL.
- [ ] **Step 3: Implement** `flux-firstboot` and the unit.
- [ ] **Step 4: Run** `scripts/test-shell.sh`, then `systemd-analyze verify firstboot/flux-firstboot.service` — Expected: tests PASS; `verify` reports nothing except that `/usr/local/bin/flux-firstboot` does not exist on this machine.
- [ ] **Step 5: Commit** `feat(firstboot): install Flux on the first boot of the new system`.

### Task 8: QEMU smoke test

**Files:**
- Create: `iso/test-qemu.sh`, `iso/tests/qemu_args_test.sh`

**Interfaces:**
- Consumes: the ISO from `iso/build.sh` (`iso/out/flux-iso-*.iso`); markers and fw_cfg name from Task 6; slugs from Tasks 1 and 4.
- Produces: `iso/test-qemu.sh [--case online|offline|console|all] [--timeout SECS] [--print] [ISO]` — default ISO = newest `iso/out/flux-iso-*.iso`, case `all`, timeout 240. Runs as a normal user, no root. Per case, in `iso/out/qemu/<case>/` (recreated): `disk.raw` = `truncate -s 32G`; `vars.fd` = copy of `/usr/share/edk2/x64/OVMF_VARS.4m.fd`. QEMU: `qemu-system-x86_64 -machine q35 -m 4096 -smp 2` + `-accel kvm -cpu host` when `/dev/kvm` is writable, else `-accel tcg -cpu max` (with a warning); `-drive if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/OVMF_CODE.4m.fd`, `-drive if=pflash,format=raw,file=vars.fd`, `-drive file=disk.raw,format=raw,if=virtio`, `-drive file=<ISO>,media=cdrom,readonly=on`, `-display none`, `-serial file:serial.log`, `-monitor unix:mon.sock,server,nowait`, `-fw_cfg name=opt/org.oarpy.flux-iso/test,string=1`, run in the background. Case differences: `online` `-device virtio-vga -nic user,model=virtio-net-pci`; `offline` `-device virtio-vga -nic none`; `console` `-vga none -nic user,model=virtio-net-pci`. Monitor commands go through `socat - UNIX-CONNECT:mon.sock`. `--print` prints each case's QEMU command line and exits 0 without starting anything.
  - Checks, each with the timeout, by polling `serial.log`: `online` (needs the host online) → `session=cage`, `ready`, `screen=welcome`; `screendump shot.ppm`, which must have ≥ 200 pixels within RGB distance 40 of cyan `34,211,238` or violet `139,92,246` (checked with an inline `python3 -I` reading the P6 file); `sendkey ret` → `screen=step-distro`. `offline` → `session=cage`, `screen=welcome`, `sendkey ret` → `screen=network`. `console` → `session=console`, `ready`, `screen=welcome`. Every case then `quit`s QEMU and asserts `stat -c %b disk.raw` is `0` (blank disk never written). Prints `PASS <case>` / `FAIL <case>: <what was missing>` with the last 20 serial lines; exit 0 only if all cases pass; work dirs are kept for inspection.

- [ ] **Step 1: Write the failing test** `iso/tests/qemu_args_test.sh` using `--print` with a dummy ISO file: `online` line contains `virtio-vga`, `-nic user`, both OVMF paths, `readonly=on`, `opt/org.oarpy.flux-iso/test`, `format=raw,if=virtio`; `offline` contains `-nic none`; `console` contains `-vga none` and no `virtio-vga`; a missing ISO path → exit non-zero naming it; `--case bogus` → exit 2.
- [ ] **Step 2: Run** `bash iso/tests/qemu_args_test.sh` — Expected: FAIL.
- [ ] **Step 3: Implement** `iso/test-qemu.sh`.
- [ ] **Step 4: Run** `scripts/test-shell.sh` — Expected: PASS. (The real boot needs the ISO the user builds; tell the user to run `./iso/test-qemu.sh` after `sudo ./iso/build.sh`.)
- [ ] **Step 5: Commit** `test(iso): boot the ISO in QEMU with OVMF and check the installer starts`.

### Task 9: CI workflow

**Files:**
- Create: `.github/workflows/iso.yml`, `iso/tests/ci_test.sh`

**Interfaces:**
- Consumes: `cargo` commands, `scripts/test-shell.sh`, `iso/build.sh` (root in the container; default `--flux-src` from GitHub), its outputs `iso/out/flux-iso-*.iso` and `.sha256`.
- Produces: workflow `iso` — `on: push` (branches `trunk`, tags `v*`), `pull_request`, `workflow_dispatch`; `permissions: contents: read`, `contents: write` only on the release job.
  - job `test`: `runs-on: ubuntu-latest`, `container: archlinux:latest`; `pacman -Syu --noconfirm --needed git rust shellcheck` before `actions/checkout@v4`; `git config --global --add safe.directory "$GITHUB_WORKSPACE"`; `cargo test --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo fmt --check`, `scripts/test-shell.sh`.
  - job `iso`: `needs: test`, `container: { image: archlinux:latest, options: --privileged }`; installs `archiso git rust`; checkout; `cargo build --release --locked`; `./iso/build.sh`; `actions/upload-artifact@v4` with the ISO and its `.sha256` (`retention-days: 7`).
  - job `release`: `if: startsWith(github.ref, 'refs/tags/v')`, `needs: iso`, `permissions: contents: write`; `actions/download-artifact@v4`; `gh release create "$GITHUB_REF_NAME" <iso> <sha256> --verify-tag --title "flux-iso $GITHUB_REF_NAME" --generate-notes` with `GH_TOKEN: ${{ github.token }}` (on `ubuntu-latest`, which has `gh`).
  - No third-party actions beyond `actions/*`.

- [ ] **Step 1: Write the failing test** `iso/tests/ci_test.sh` (grep-level, the file is not run here): the workflow exists; has `archlinux:latest`, `--privileged`, `cargo build --release --locked`, `./iso/build.sh`, `scripts/test-shell.sh`, `tags:` with `v*`, `contents: write`, `gh release create`, `.sha256`; no `sudo`; no `uses:` other than `actions/`.
- [ ] **Step 2: Run** `bash iso/tests/ci_test.sh` — Expected: FAIL.
- [ ] **Step 3: Write** `.github/workflows/iso.yml`.
- [ ] **Step 4: Run** `scripts/test-shell.sh`; if `actionlint` is on `PATH`, `actionlint .github/workflows/iso.yml` — Expected: PASS (no YAML parser is installed here; read the file once more for indentation).
- [ ] **Step 5: Commit** `ci: build the ISO and publish it on tags`.
