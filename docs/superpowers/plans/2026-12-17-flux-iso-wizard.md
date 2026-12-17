# flux-iso Wizard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `flux-iso` binary that shows the Flux-styled welcome screen, the nine-step wizard, the summary and the erase confirmation, probes the real machine read-only, and saves/loads plans — everything up to the moment the engine (plan 3) would start.

**Architecture:** One Rust crate. `probe/` reads the machine (files under a root prefix plus read-only commands behind a `Runner` trait) into an `Inventory`. The wizard fills a `Draft`, which becomes a `Plan` (JSON, no secrets) once complete; `plan/validate.rs` checks it against the `Inventory` and the `Mode`. `ui/` is a ratatui state machine (`App`) whose screens render with the Flux theme; `main.rs` runs the event loop and turns the `App`'s `Outcome` into an exit. Nothing in this plan changes the system. Left for later plans: the Red (Wi-Fi) step and applying the keymap live (plan 5), the NVIDIA warning and GPU summary row (plan 4), the engine and progress screens (plan 3).

**Tech Stack:** Rust (edition 2024, stable), `ratatui` (with its `crossterm` re-export), `serde` + `serde_json`, `unicode-width`; dev: `insta`, `tempfile`.

**Spec:** `/home/adrao/Projects/flux-workspace/flux-iso/docs/superpowers/specs/2026-12-17-flux-iso-design.md` (sections "Lo que ve el usuario", "Modos", "Discos", "Plan"). Visual reference: `/home/adrao/Projects/flux-workspace/.superpowers/brainstorm/84924-1797534134/content/full-flow-v5.html` (screens 1 and 3–13) and the Flux installer it imitates, `/home/adrao/Projects/flux-workspace/flux/install/tui.py`.

## Global Constraints

- Repo: `/home/adrao/Projects/flux-workspace/flux-iso` (new; `git init -b trunk`). Creating `oarpy/flux-iso` on GitHub and pushing are the user's call — never do them unasked.
- Commits carry no Claude attribution; commit as `git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit ...`.
- Prerequisite: a Rust toolchain. On this machine `cargo` is not on `PATH`; before Task 1 ask the user to install it (`sudo pacman -S rustup && rustup default stable`). Do not install it yourself.
- `Cargo.toml`: `name = "flux-iso"`, `edition = "2024"`, `license = "AGPL-3.0-or-later"`, `repository = "https://github.com/oarpy/flux-iso"`, release profile `lto = true`, `codegen-units = 1`, `strip = true` (as `flux-core`). `rustfmt.toml`: `max_width = 120`, `use_small_heuristics = "Max"`.
- Runtime dependencies only: `ratatui`, `serde` (derive), `serde_json`, `unicode-width`. No CLI, async, regex or error crates; the CLI is hand-written with a `USAGE` const like `flux-core/src/cli.rs`. Use `ratatui::init()`/`ratatui::restore()` (they install the panic hook that restores the terminal).
- Palette (RGB), copied from `tui.py` `Theme`: cyan `34,211,238`; violet `139,92,246`; muted `148,163,184`; success `52,211,153`; warn `251,191,36`; danger `248,113,113`; rule `51,65,85`; dim `100,116,139`; dark fg `15,23,42`.
- Disks: minimum size `20 * 1024^3` bytes; stable id preference: by-id with prefix `ata-`, `nvme-`, `scsi-`, `usb-`, `virtio-`, `mmc-`; then any other by-id; then by-path; never a `-part` link.
- Minimum terminal: 80×24. Every user-facing string comes from `src/i18n.rs` (English and Spanish).
- Plan JSON: field `version` = `1`; no secret ever in it; written with mode `0600`.
- Mode is Real only when: euid is 0, `/run/archiso` exists, and `--dry-run` was not given. Otherwise Simulation, and every screen shows the badge (`◆ Simulación · sin cambios` / `◆ Simulation · no changes`).

## Review Focus

- Terminal smaller than 80×24, or resized below it mid-wizard → a centred "make the terminal bigger" message, no panic, state kept; growing it back restores the screen. (Task 6)
- No eligible disk at all (only the USB, or every disk under 20 GiB) → the disk step says why each is unavailable and Enter does not advance. (Task 8)
- A loaded plan whose disk is gone, now in use, or whose app left the catalog → the summary marks the row in red with the reason, and Install stays disabled until it is fixed. (Task 10)
- Long or odd disk models / app labels (wide Unicode, 60+ chars) → truncated by display width with `…`, borders stay aligned. (Task 6, Task 8)
- Ctrl+C anywhere, or a panic → terminal restored (no raw mode, cursor visible), exit code 130 for Ctrl+C. (Task 10)

---

### Task 1: Crate, CLI and mode

**Files:**
- Create: `Cargo.toml`, `rustfmt.toml`, `.gitignore` (`/target`), `LICENSE` (copy from `../flux-core/LICENSE`), `src/main.rs`, `src/cli.rs`, `src/mode.rs`
- Test: unit tests in `src/cli.rs` and `src/mode.rs`

**Interfaces:**
- Produces:
  - `cli::parse(args: impl IntoIterator<Item = String>) -> Result<cli::Command, String>`; `enum Command { Run(Options), Help, Version }`
  - `struct Options { dry_run: bool, plan: Option<PathBuf>, export_plan: Option<PathBuf>, lang: Option<String>, experimental_install: bool, flux_dir: PathBuf, root: PathBuf }` — `flux_dir` defaults to `/usr/share/flux-iso/flux` (`--flux-dir`), `root` to `/` (`--root`, for development and tests)
  - `cli::USAGE: &str`
  - `mode::detect(dry_run: bool, euid: u32, archiso_marker: &Path) -> Mode`; `enum Mode { Real, Simulation(SimReason) }`; `enum SimReason { DryRunFlag, NotRoot, NotLiveIso }` (first failing condition in that order)

- [ ] **Step 1: Write the failing tests.** `cli`: `parse(["--dry-run","--plan","p.json"])` → `Run` with `dry_run && plan == Some("p.json")`; `--help` → `Help`; `--version` → `Version`; `--plan` without value → `Err` naming `--plan`; unknown flag `--x` → `Err` naming it; no args → defaults above. `mode`: `detect(true, 0, existing)` → `Simulation(DryRunFlag)`; `detect(false, 1000, existing)` → `Simulation(NotRoot)`; `detect(false, 0, missing)` → `Simulation(NotLiveIso)`; `detect(false, 0, existing)` → `Real` (use a `tempfile` dir as the marker).
- [ ] **Step 2: Run** `cargo test` — Expected: compile errors / FAIL.
- [ ] **Step 3: Implement** `cli.rs` and `mode.rs`; `main.rs` parses, prints `USAGE` / `env!("CARGO_PKG_VERSION")`, and for `Run` prints the detected mode and exits 0 (replaced in Task 10). Read the euid from `/proc/self/status` (`Uid:` line, second field) in `mode::current_euid() -> u32`, so no `libc` dependency is needed.
- [ ] **Step 4: Run** `cargo test && cargo clippy -- -D warnings && cargo fmt --check` — Expected: all pass.
- [ ] **Step 5: Commit** — `git init -b trunk` first; message `feat: crate, command line and simulation mode`.

### Task 2: Plan, draft and secrets

**Files:**
- Create: `src/plan/mod.rs`
- Test: unit tests in `src/plan/mod.rs`

**Interfaces:**
- Produces:
  - `#[serde(deny_unknown_fields)] struct Plan { version: u32, distro: Distro, locale: String, keymap: String, timezone: String, system_disk: DiskId, home_disk: Option<DiskId>, root_size_gib: Option<u64>, filesystem: Filesystem, encrypt: bool, bootloader: Bootloader, hostname: String, username: String, compositor: Compositor, optional_pkgs: Vec<String> }`
  - enums serialized kebab-case: `Distro { Arch, Cachyos }` (`"arch"`, `"cachyos"`), `Filesystem { Btrfs, Ext4 }`, `Bootloader { SystemdBoot, Grub }` (`"systemd-boot"`, `"grub"`), `Compositor { Hyprland, Niri, Sway, Mango, Umbriel }`; each with `fn label(&self) -> &'static str` (`"CachyOS"`, `"systemd-boot"`, `"Hyprland"`…) and `const ALL: [Self; N]`
  - `#[serde(transparent)] struct DiskId(pub String)` — the stable link path
  - `enum StepId { Distro, Locale, Timezone, Disk, Storage, User, Compositor, Apps, Summary }` with `const ALL`, `fn index(self) -> usize` (0–8)
  - `struct Draft` — every `Plan` field as `Option`, except defaults: `filesystem = Btrfs`, `bootloader = SystemdBoot`, `encrypt = false`, `root_size_gib = None`, `home_disk = None`, `optional_pkgs = []`. `Draft::missing(&self) -> Vec<StepId>` (steps whose required field is `None`: distro, locale+keymap→`Locale`, timezone, system_disk→`Disk`, hostname+username→`User`, compositor); `Draft::to_plan(&self) -> Option<Plan>`; `impl From<Plan> for Draft`
  - `struct SecretsInput { password: String, password_again: String, passphrase: String, passphrase_again: String }` (no `Serialize`; `Debug` prints `<hidden>` for every field)
  - `Plan::to_json(&self) -> String` (pretty), `Plan::from_json(&str) -> Result<Plan, PlanError>`, `Plan::save(&self, &Path) -> io::Result<()>` (mode `0600`), `Plan::load(&Path) -> Result<Plan, PlanError>`; `enum PlanError { Io(io::Error), Json(String), Version(u32) }`

- [ ] **Step 1: Write the failing tests:** round-trip of a full CachyOS plan equals itself; JSON contains `"distro": "cachyos"`, `"bootloader": "systemd-boot"`, `"version": 1`; `from_json` with an extra field `"password"` → `Err(Json)`; `version: 2` → `Err(Version(2))`; `save` then file mode `& 0o777 == 0o600`; `format!("{:?}", SecretsInput{password:"hunter2".into(),..})` does not contain `hunter2`; `Draft::default().missing()` == `[Distro, Locale, Timezone, Disk, User, Compositor]`; a draft with all of those set → `to_plan()` is `Some` and `missing()` is empty.
- [ ] **Step 2: Run** `cargo test plan::` — Expected: FAIL.
- [ ] **Step 3: Implement** `src/plan/mod.rs`.
- [ ] **Step 4: Run** `cargo test plan::` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(plan): installation plan, draft and secrets`.

### Task 3: Disk probe

**Files:**
- Create: `src/probe/mod.rs` (module root, `Runner` trait), `src/probe/disks.rs`, `tests/fixtures/lsblk-two-disks-usb.json`, `tests/fixtures/lsblk-in-use.json`, `tests/fixtures/lsblk-small-and-ro.json`
- Test: unit tests in `src/probe/disks.rs`

**Interfaces:**
- Consumes: `plan::DiskId`.
- Produces:
  - `trait Runner { fn output(&self, program: &str, args: &[&str]) -> io::Result<String>; fn online(&self) -> bool; }` and `struct SystemRunner` (real commands; `online` = `TcpStream::connect_timeout` to `archlinux.org:443`, 3 s)
  - `struct Disk { id: DiskId, dev: PathBuf, model: String, size_bytes: u64, transport: String, contents: Vec<String>, availability: Availability }`
  - `enum Availability { Available, InUse(InUse), Excluded(Excluded) }`; `enum InUse { Mounted(String), Swap, OpenVolume(String), InstallMedium }`; `enum Excluded { TooSmall, ReadOnly, NoStableId }`
  - `const MIN_DISK_BYTES: u64`
  - `disks::stable_id(links: &[(PathBuf, PathBuf)], dev: &Path) -> Option<DiskId>` — `links` are `(link, resolved target)`
  - `disks::parse(lsblk_json: &str, links: &[(PathBuf, PathBuf)], swaps: &str) -> Result<Vec<Disk>, String>`
  - `disks::LSBLK_ARGS: [&str; N]` = `["--json", "--bytes", "--tree", "-o", "NAME,PATH,TYPE,SIZE,RO,TRAN,MODEL,FSTYPE,MOUNTPOINTS"]`
  - `disks::collect(runner: &dyn Runner, root: &Path) -> Result<Vec<Disk>, String>` (runs lsblk, reads `{root}/dev/disk/by-id`, `by-path`, `{root}/proc/swaps`)

- [ ] **Step 1: Write the fixtures** by hand in lsblk's JSON tree shape (`{"blockdevices":[{"name":..., "children":[...]}]}`): (a) an NVMe 2 TB with `ntfs` + `vfat` partitions, a SATA 4 TB with no partitions, a USB 32 GB whose partition is `iso9660`, a `zram0`, a `loop0`, a `sr0` (type `rom`); (b) a disk with a partition mounted at `/`, a disk whose partition is listed in a swaps text, a disk with a `crypt` child; (c) a 16 GiB disk and a read-only 500 GB disk.
- [ ] **Step 2: Write the failing tests:**
  - `stable_id` picks `nvme-Samsung_SSD_990_PRO_2TB_X` over `nvme-eui.0025…` and over a by-path link; ignores `…-part1`; returns `None` with only partition links.
  - fixture (a): three disks (zram, loop, rom excluded); NVMe `Available` with `contents == ["ntfs", "vfat"]`; SATA `Available` with empty contents; USB `InUse(InstallMedium)`.
  - fixture (b): `InUse(Mounted("/"))`, `InUse(Swap)`, `InUse(OpenVolume("crypt"))`.
  - fixture (c): `Excluded(TooSmall)`, `Excluded(ReadOnly)`; a disk with no link → `Excluded(NoStableId)`.
  - Order of checks when several apply: `Excluded` before `InUse`.
- [ ] **Step 3: Run** `cargo test probe::disks` — Expected: FAIL.
- [ ] **Step 4: Implement** `probe/mod.rs` and `probe/disks.rs`. Within a tier, pick the lexicographically smallest link, so the id is deterministic.
- [ ] **Step 5: Run** `cargo test probe::disks` — Expected: PASS.
- [ ] **Step 6: Commit** `feat(probe): list disks with stable ids and availability`.

### Task 4: System, catalogs and inventory

**Files:**
- Create: `src/probe/system.rs`, `src/probe/catalogs.rs`, `tests/fixtures/root/` (fake filesystem: `proc/cpuinfo`, `proc/meminfo`, `proc/swaps`, `usr/share/i18n/SUPPORTED`, `usr/share/zoneinfo/zone1970.tab`, `usr/share/kbd/keymaps/i386/qwerty/us.map.gz`, `.../qwerty/la-latin1.map.gz`, `.../qwerty/es.map.gz` (empty files are fine), `sys/firmware/efi/.keep`, `dev/disk/by-id/` symlinks matching fixture (a)), `tests/fixtures/flux/install/optional-packages.json` (copy of the real one), `tests/fixtures/ldso-v3.txt`, `tests/fixtures/ldso-v4.txt`, `tests/fixtures/lspci-mm.txt`, `tests/common/mod.rs` (`FakeRunner`)
- Modify: `src/probe/mod.rs`
- Test: unit tests in each file; `tests/inventory.rs`

**Interfaces:**
- Consumes: `disks::collect`, `Runner`.
- Produces:
  - `enum CpuLevel { X86_64, V3, V4 }`; `system::cpu_level(ldso_help: &str, cpuinfo: &str) -> CpuLevel` — `V4` only when the help says `x86-64-v4 (supported` **and** the flags line has ` avx512f `; `V3` when it says `x86-64-v3 (supported`; else `X86_64`
  - `system::cpu_model(cpuinfo: &str) -> Option<String>`, `system::mem_total_bytes(meminfo: &str) -> Option<u64>`, `system::gpu_names(lspci_mm: &str) -> Vec<String>` (classes `VGA compatible controller`, `3D controller`, `Display controller`; `"<vendor> <device>"`)
  - `catalogs::utf8_locales(supported: &str) -> Vec<String>` (lines ending ` UTF-8`, first column), `catalogs::keymaps(dir: &Path) -> Vec<String>` (recursive `*.map.gz` stems, sorted, deduped), `catalogs::timezones(zone1970_tab: &str) -> Vec<String>` (third column, sorted, plus `"UTC"`)
  - `struct AppCatalog { categories: Vec<AppCategory> }`, `struct AppCategory { id: String, label: String, apps: Vec<App> }`, `struct App { name: String, label: String, aur: bool }`; `catalogs::apps(json: &str) -> Result<AppCatalog, String>` (ignores the other keys of `optional-packages.json`)
  - `struct Inventory { disks: Vec<Disk>, cpu_model: String, cpu_level: CpuLevel, mem_bytes: u64, gpus: Vec<String>, uefi: bool, online: bool, locales: Vec<String>, keymaps: Vec<String>, timezones: Vec<String>, apps: AppCatalog }`
  - `probe::collect(root: &Path, flux_dir: &Path, runner: &dyn Runner) -> Result<Inventory, String>` — `uefi` = `{root}/sys/firmware/efi` exists; ld.so is `{root}/lib/ld-linux-x86-64.so.2 --help` run through the runner; apps from `{flux_dir}/install/optional-packages.json`
  - `tests/common::FakeRunner { outputs: HashMap<String, String>, online: bool }` keyed by `"program arg1 arg2…"`

- [ ] **Step 1: Write the failing tests:** `cpu_level` → `V4` (v4 text + avx512f), `V3` (v4 text without avx512f), `V3` (v3 text), `X86_64` (neither); `gpu_names` on a fixture with an AMD VGA and an NVIDIA 3D controller returns both; `utf8_locales` keeps `es_AR.UTF-8`, drops `es_AR ISO-8859-1`; `keymaps` returns `["es", "la-latin1", "us"]`; `timezones` contains `America/Argentina/Buenos_Aires` and `UTC`; `apps` on the real catalog has 6 categories, first `ai_agents` with `claude-code` `aur == true`; `tests/inventory.rs`: `collect(fixtures/root, fixtures/flux, FakeRunner)` gives 3 disks, `uefi == true`, `cpu_level == V3`, `mem_bytes > 0`.
- [ ] **Step 2: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 3: Implement** `system.rs`, `catalogs.rs`, `probe::collect`.
- [ ] **Step 4: Run** `cargo test` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(probe): hardware, catalogs and inventory`.

### Task 5: Plan validation

**Files:**
- Create: `src/plan/validate.rs`
- Test: unit tests in `src/plan/validate.rs` (build `Inventory` values in code)

**Interfaces:**
- Consumes: `Plan`, `SecretsInput`, `Inventory`, `Disk`, `Availability`, `Mode`, `StepId`.
- Produces:
  - `enum Problem { BadHostname, BadUsername, ReservedUsername, DiskNotFound(DiskId), DiskInUse(DiskId, InUse), DiskExcluded(DiskId, Excluded), HomeSameAsSystem, RootTooSmall, RootTooLarge, UnknownLocale, UnknownKeymap, UnknownTimezone, UnknownApp(String), PasswordEmpty, PasswordMismatch, PassphraseTooShort, PassphraseMismatch }` with `fn step(&self) -> StepId`
  - `validate_plan(plan: &Plan, inv: &Inventory, mode: &Mode) -> Vec<Problem>`
  - `validate_secrets(plan: &Plan, s: &SecretsInput) -> Vec<Problem>`
  - `valid_hostname(&str) -> bool`: 1–63 chars, `[a-z0-9-]`, no leading/trailing `-`
  - `valid_username(&str) -> bool`: 1–32 chars, first `[a-z_]`, rest `[a-z0-9_-]`
  - `RESERVED_USERNAMES`: `root bin daemon mail ftp http nobody dbus polkitd sddm git uuidd avahi colord rtkit systemd-network systemd-resolve systemd-timesync systemd-coredump`

- [ ] **Step 1: Write the failing tests:** hostnames `flux-pc` ok, `Flux` / `-a` / `a-` / 64 chars bad; usernames `adrao` ok, `1abc` / `Ab` bad, `root` → `ReservedUsername`; in `Mode::Real` a disk `InUse(InstallMedium)` → `DiskInUse`, in Simulation the same disk → no problem; missing id → `DiskNotFound`; home == system → `HomeSameAsSystem`; `root_size_gib = Some(19)` → `RootTooSmall`; root size > disk GiB − 2 → `RootTooLarge`; unknown locale/keymap/timezone/app each reported; secrets: empty password → `PasswordEmpty`, mismatch → `PasswordMismatch`; `encrypt` with 7-char passphrase → `PassphraseTooShort`; mismatch → `PassphraseMismatch`; `encrypt == false` ignores the passphrase fields; each problem's `step()` (`BadHostname → User`, `UnknownApp → Apps`, `DiskInUse → Disk`, `PassphraseTooShort → Storage`).
- [ ] **Step 2: Run** `cargo test plan::validate` — Expected: FAIL.
- [ ] **Step 3: Implement** `validate.rs`.
- [ ] **Step 4: Run** `cargo test plan::validate` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(plan): validate plans and secrets against the machine`.

### Task 6: Theme, logo, widgets and strings

**Files:**
- Create: `src/ui/mod.rs`, `src/ui/theme.rs`, `src/ui/logo.rs`, `src/ui/widgets.rs`, `src/i18n.rs`, `tests/common/render.rs` (`fn render_to_string(draw: impl FnOnce(&mut Frame), w: u16, h: u16) -> String` over `TestBackend`, trailing spaces trimmed)
- Test: unit tests in `theme.rs`, `logo.rs`; `tests/widgets.rs` with `insta` snapshots

**Interfaces:**
- Produces:
  - `enum Depth { True, Ansi256, Ansi16, Mono }`; `theme::detect_depth(get: &dyn Fn(&str) -> Option<String>) -> Depth` — same rules as `Theme.__init__` in `tui.py`: `NO_COLOR` set or `TERM=dumb` → `Mono`; `COLORTERM` `truecolor`/`24bit`, or `TERM` containing `kitty|foot|alacritty|ghostty|wezterm|direct`, or `TERM_PROGRAM` in `wezterm|ghostty|iterm.app|vscode|hyper` → `True`; `TERM` containing `256color` → `Ansi256`; else `Ansi16`
  - `struct Theme { depth: Depth }`, `Theme::fg(&self, rgb: Rgb) -> Style`, `Theme::gradient(&self, t: f32) -> Color` (cyan at 0, violet at 1, linear), palette consts `CYAN`, `VIOLET`, `MUTED`, `SUCCESS`, `WARN`, `DANGER`, `RULE`, `DIM`, `DARK_FG`. `Ansi16` maps to the nearest of `tui.py`'s `basic_fg` table (cyan→`LightCyan`, violet→`LightMagenta`, success→`LightGreen`, warn→`LightYellow`, danger→`LightRed`, muted→`Gray`, dim/rule→`DarkGray`); `Mono` → no colour, bold/reverse only.
  - `logo::WORDMARK_L/M/S: [&str; N]` built by porting `compose_wordmark` and `bitmap_to_halfblocks` with the glyph tables from `tui.py` (`WORDMARK_GLYPHS_L/M/S`); `logo::MARK: [&str; 9]` — the half-block mark, pasted from `python3 ../flux/install/tui.py --snapshot - --size 110x32 --logo-mode blocks --state fresh` (welcome frame, the 9 rows left of the wordmark); `logo::render(area, buf, theme, size: LogoSize)` paints each column with `theme.gradient(x / width)`
  - `widgets`: `header(title, subtitle, sim_badge: Option<&str>)` (mini wordmark `WORDMARK_S` left, version right, badge in warn colour), `step_rail(current: StepId, values: &[Option<String>; 9])` (`●` success / `▸` cyan bold / `○` dim, value in dim), `progress_bar(ratio)` (`━` cyan→violet filled, `─` rule rest), `key_bar(&[(&str, &str)], right: Option<&str>)`, `RadioList`, `CheckList` (with section labels in violet bold and right-aligned tag), `FilterList` (`⌕` query line, `n of m` count), `TextInput { masked: bool }`, `too_small(area, buf, theme, strings)`; every text placed through `fit(text, width) -> String` (display-width truncation with `…`)
  - `enum Lang { En, Es }`, `struct Strings { … }` with one `&'static str` field per UI text, `i18n::strings(Lang) -> &'static Strings`, `i18n::lang_for(locale: &str) -> Lang` (`es_*` → `Es`, else `En`)

- [ ] **Step 1: Write the failing tests:** `detect_depth` for `NO_COLOR=1` → `Mono`, `TERM=foot` → `True`, `TERM=xterm-256color` → `Ansi256`, `TERM=linux` → `Ansi16`; `gradient(0.0) == Rgb(34,211,238)` and `gradient(1.0) == Rgb(139,92,246)` in `True`; every wordmark and `MARK` is rectangular (all rows same display width) and `WORDMARK_L` has 5 rows; `fit("Samsung SSD 990 PRO 2TB", 10) == "Samsung S…"` and `fit` on `"日本語ディスク"` respects width 7; snapshots at 100×30 of `header` + `step_rail(Disk)` + `key_bar`; `too_small` at 60×20 shows the Spanish text; a `CheckList` row with a 70-char label at width 50 keeps its right border.
- [ ] **Step 2: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 3: Implement** the four files. `Strings` starts with the texts Tasks 7–10 need; each later task adds its fields to both languages.
- [ ] **Step 4: Run** `cargo test`, then `cargo insta review` and check each snapshot against the mockup by eye — Expected: PASS, snapshots accepted.
- [ ] **Step 5: Commit** `feat(ui): Flux theme, logo, widgets and strings`.

### Task 7: App, welcome and steps 1–3

**Files:**
- Create: `src/ui/app.rs`, `src/ui/screens/mod.rs`, `src/ui/screens/welcome.rs`, `src/ui/screens/leave.rs`, `src/ui/screens/distro.rs`, `src/ui/screens/locale.rs`, `src/ui/screens/timezone.rs`, `tests/common/keys.rs` (`fn press(app: &mut App, keys: &str) -> Outcome`, keys space-separated: `down up enter esc tab space bs ctrl-c` or literal text)
- Test: `tests/wizard_start.rs`

**Interfaces:**
- Consumes: `Inventory`, `Mode`, `Draft`, `StepId`, widgets, `Strings`.
- Produces:
  - `enum Screen { Welcome, Leave(Box<Screen>), Step(StepId), DiskSpace, ConfirmErase }`
  - `enum Outcome { Continue, Quit, Install(Plan, SecretsInput), Export(Plan) }`
  - `struct App { screen: Screen, draft: Draft, secrets: SecretsInput, inv: Inventory, mode: Mode, lang: Lang, return_to_summary: bool, toast: Option<String>, … }`
  - `App::new(inv: Inventory, mode: Mode, lang: Lang, loaded: Option<Plan>, export_to: Option<PathBuf>) -> App` (loaded → `Step(Summary)`)
  - `App::handle(&mut self, key: KeyEvent) -> Outcome`, `App::draw(&mut self, f: &mut Frame)`
  - Step navigation rule used by every step: Enter on a valid choice → next step, or `Step(Summary)` when `return_to_summary`; Esc → previous step, and Esc on `Distro` (or on Welcome) → `Leave`; Tab → `Step(Summary)` only when `draft.missing()` is empty, else toast "complete the required steps"; Ctrl+C → `Quit` from any screen.

- [ ] **Step 1: Write the failing tests** (FakeRunner inventory from Task 4, Simulation mode, Spanish):
  - Welcome snapshot at 100×30: logo, `Instalador del sistema`, hardware line `<cpu> · <gpu> · <n> GiB · 3 discos`, checks box (UEFI ✓, internet ✓/✗, disks available count), badge.
  - In `Mode::Real` with `uefi == false`, Welcome shows the not-supported message and Enter does not leave it; in Simulation it continues.
  - `press("enter")` → `Step(Distro)`; `press("esc")` on Distro → `Leave`; `press("n")` → back to Distro; `press("esc y")` → `Outcome::Quit`.
  - Distro: CachyOS first and preselected, shows the detected CPU level line (`x86-64-v3`); `down enter` sets `Distro::Arch` and moves to Locale.
  - Locale: typing `es_AR` filters, `enter` picks `es_AR.UTF-8` and the UI switches to Spanish strings; Tab moves to the keymap list; `la-latin1` picked with `enter` → Timezone. Default timezone proposal for `es_AR` is `America/Argentina/Buenos_Aires` (map locale country → first zone of that country in `zone1970.tab`, `UTC` when none).
  - Timezone: typing `cordoba` shows `America/Argentina/Cordoba`; `enter` → Disk.
  - Tab before all required steps → toast, screen unchanged.
  - Snapshots of the Distro, Locale and Timezone screens at 100×30.
- [ ] **Step 2: Run** `cargo test --test wizard_start` — Expected: FAIL.
- [ ] **Step 3: Implement** `app.rs` and the five screens.
- [ ] **Step 4: Run** `cargo test --test wizard_start`, review snapshots — Expected: PASS.
- [ ] **Step 5: Commit** `feat(ui): welcome screen and the first three steps`.

### Task 8: Steps 4–5 (disk, space, storage)

**Files:**
- Create: `src/ui/screens/disk.rs`, `src/ui/screens/disk_space.rs`, `src/ui/screens/storage.rs`
- Modify: `src/ui/app.rs`, `src/i18n.rs`
- Test: `tests/wizard_disks.rs`

**Interfaces:**
- Consumes: `Disk`, `Availability`, `validate_secrets`, `RadioList`, `TextInput`.
- Produces: `Screen::DiskSpace` flow: `Step(Disk)` → `DiskSpace` → `Step(Storage)`.

- [ ] **Step 1: Write the failing tests:**
  - Disk list shows every non-excluded disk: model, transport, size (binary units, one decimal: `1.8 TiB`), the stable id in dim, contents line (`ntfs, vfat` → "Tiene: NTFS, FAT32" / "Vacío") and, for `InUse`, the reason in dim with the row not selectable in Real mode (selectable with "[en uso: solo simulación]" in Simulation). Excluded disks appear at the bottom, dim, with their reason.
  - With no selectable disk in Real mode, Enter shows a toast and does not advance.
  - `enter` on the NVMe → `DiskSpace`; when another `Available` disk exists it offers "/home en <model>" (default No); otherwise only the size section. Size: "Usar todo el espacio" (default) or "Elegir tamaño de /" with a numeric `TextInput` in GiB; 19 → inline `RootTooSmall` message, Enter blocked.
  - Choosing the home disk sets `draft.home_disk`; going back to Disk and choosing the SATA disk as system clears a home disk equal to it.
  - Storage: btrfs default, ext4; encryption toggle with ←→; when on, two masked inputs; `validate_secrets` messages inline (`✓ coinciden` / `✗ no coinciden`, under 8 chars); bootloader systemd-boot default, GRUB.
  - A 70-char disk model is truncated with `…` and the right border stays aligned.
  - Snapshots of the three screens at 100×30.
- [ ] **Step 2: Run** `cargo test --test wizard_disks` — Expected: FAIL.
- [ ] **Step 3: Implement** the three screens.
- [ ] **Step 4: Run** `cargo test --test wizard_disks`, review snapshots — Expected: PASS.
- [ ] **Step 5: Commit** `feat(ui): disk, space and storage steps`.

### Task 9: Steps 6–8 (user, compositor, apps)

**Files:**
- Create: `src/ui/screens/user.rs`, `src/ui/screens/compositor.rs`, `src/ui/screens/apps.rs`
- Modify: `src/ui/app.rs`, `src/i18n.rs`
- Test: `tests/wizard_choices.rs`

**Interfaces:**
- Consumes: `valid_hostname`, `valid_username`, `RESERVED_USERNAMES`, `validate_secrets`, `AppCatalog`, `CheckList`, `FilterList`.

- [ ] **Step 1: Write the failing tests:**
  - User: four fields (equipo, usuario, contraseña, repetir), Tab/↓ move between them; invalid hostname/username show the rule inline in danger colour and Enter does not advance; `root` → reserved message; passwords masked (`•`), mismatch shown; valid input → Compositor.
  - Compositor: the five in `Compositor::ALL` order, Hyprland preselected; Mango and Umbriel carry the dim note "se instala en el primer arranque".
  - Apps: categories in catalog order with violet labels; `space` toggles; `/` then `zen` filters to Zen Browser; AUR apps show the `AUR` tag; the count line `N elegidas`; Enter → Summary; selection order stored in `draft.optional_pkgs` follows catalog order, not click order.
  - Snapshots of the three screens at 100×30.
- [ ] **Step 2: Run** `cargo test --test wizard_choices` — Expected: FAIL.
- [ ] **Step 3: Implement** the three screens.
- [ ] **Step 4: Run** `cargo test --test wizard_choices`, review snapshots — Expected: PASS.
- [ ] **Step 5: Commit** `feat(ui): user, compositor and apps steps`.

### Task 10: Summary, erase confirmation, plans and the main loop

**Files:**
- Create: `src/ui/screens/summary.rs`, `src/ui/screens/confirm.rs`, `src/run.rs`
- Modify: `src/main.rs`, `src/ui/app.rs`, `src/i18n.rs`
- Test: `tests/wizard_summary.rs`, `tests/cli_plans.rs`

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `run::run(opts: Options) -> ExitCode` — collects the inventory (`probe::collect(&opts.root, &opts.flux_dir, &SystemRunner)`), detects the mode, loads `--plan` if given (load error → message on stderr, exit 2), runs the event loop with `ratatui::init()`/`restore()`, polling events every 100 ms; `Outcome::Quit` → 0 (130 when caused by Ctrl+C), `Export(plan)` → saves to `--export-plan`, prints the path, 0; `Install(..)` → prints "the installation engine is not built yet (plan 3)" and exits 3
  - Summary rows, one per step, value or "falta" in warn; system and home disks in danger with "(se borra entero)"; problems from `validate_plan` + `validate_secrets` under their row in danger; Enter on a row → that step with `return_to_summary = true`; buttons Instalar (or "Guardar y salir" with `--export-plan`), Guardar plan (`s`; path = `--export-plan` or `./flux-iso-plan.json`; toast with the path), Salir. Install/Export disabled while any problem exists or `draft.missing()` is not empty.
  - Confirm: lists the disks to erase (model, size, contents); typing the word `BORRAR` (Es) / `ERASE` (En), case-sensitive, enables Enter → `Outcome::Install(plan, secrets)`; Esc → Summary.

- [ ] **Step 1: Write the failing tests:**
  - Full walk with `press` from Welcome to Summary (CachyOS, es_AR, latam, Buenos Aires, NVMe, /home on SATA, btrfs + LUKS, flux-pc/adrao, Hyprland, Zen + glab) → summary snapshot at 100×30 matches the mockup's rows.
  - Enter on "Compositor" row → Compositor step; `down enter` → back on Summary with Niri.
  - `App::new` with a loaded plan whose `system_disk` is not in the inventory → Summary shows `DiskNotFound` under Disco, Install disabled; same for an app not in the catalog.
  - Loaded plan → passwords "falta"; Install disabled until filled via the User step.
  - Confirm: `BORRA` + enter → nothing; `BORRAR` + enter → `Outcome::Install` with the plan; esc → Summary.
  - With `export_to` set, the primary button reads "Guardar y salir" and returns `Outcome::Export`.
  - Ctrl+C from any screen → `Quit`.
  - `tests/cli_plans.rs` (runs the built binary): `flux-iso --plan missing.json --root tests/fixtures/root --flux-dir tests/fixtures/flux` exits 2 with the path in stderr; `--help` prints `USAGE`.
- [ ] **Step 2: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 3: Implement** summary, confirm, `run.rs`; `main.rs` calls `run::run`.
- [ ] **Step 4: Run** `cargo test && cargo clippy -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Try it by hand** in a real terminal: `cargo run -- --dry-run --flux-dir ../flux` (real machine, simulation), walk to the confirmation, resize the terminal below 80×24 and back, press Ctrl+C — the terminal must come back clean. Then `cargo run -- --dry-run --flux-dir ../flux --export-plan /tmp/p.json` and `cargo run -- --dry-run --flux-dir ../flux --plan /tmp/p.json`.
- [ ] **Step 6: Commit** `feat: summary, erase confirmation and plan files`.
