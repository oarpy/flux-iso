# flux-iso Install Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make "Instalar" install: a single `Exec` point (real and simulated) with a log, the 14 OMI steps for Arch and CachyOS (NVIDIA included), step 13 preparing Flux's first boot, and the install, error and final screens wired into `run.rs` — roadmap plans 3 and 4 merged.

**Architecture:** `src/engine/` holds `Exec` (`RealExec` runs commands; `SimExec` records each command and each file, secrets as `<oculta>`), `Log` (file 0600 + live line callback), and the 14 steps as functions over a `Job` (plan context + exec + log). Steps only call `Job` helpers, so running the engine with `SimExec` under a fixture root *is* the pure "what would this plan do" layer: golden tests snapshot its transcript without root. `src/distro/` holds Arch/CachyOS data and the pacman.conf rewriting; `src/probe/gpu.rs` adds NVIDIA detection. The engine runs on a thread and reports `Progress` events over a channel; the `App` gains `Installing`, `Failed` and `Done` screens fed by those events, and `run.rs` starts, retries and finishes installs. Out of scope: the ISO, the first-boot service itself and the Red step (plan 5, written in parallel) — this plan only consumes its fixed contract (see Task 6).

**Tech Stack:** Rust (edition 2024, stable), `ratatui` (crossterm re-export), `serde` + `serde_json`, `unicode-width`; dev: `insta`, `tempfile`. No new dependencies: threads and `std::sync::mpsc` for the engine, `std::process::Command` for commands, `std::path::absolute` for paths.

**Spec:** `/home/adrao/Projects/flux-workspace/flux-iso/docs/superpowers/specs/2026-12-17-flux-iso-design.md` (sections "Instalación", "Final", "Modos", "Discos", "Motor de instalación", "NVIDIA", "Plan", "Flux en el sistema nuevo", "Pruebas"); roadmap `docs/superpowers/plans/2026-12-17-flux-iso-roadmap.md`. Reference engine (read-only, Bash): OMI in `oarpy/Om` — read any file with `gh api repos/oarpy/Om/contents/<path> --jq .content | base64 -d`: `docs/omi.md` (sections "Installation", "Boot entries", "Distributions"), `modules/omi/installation/*.sh`, `modules/omi/disks/layout.sh`, `modules/omi/distros/{archlinux,cachyos}/`. Visual reference for the screens: `render_progress_screen` and `render_complete_screen` in `/home/adrao/Projects/flux-workspace/flux/install/tui.py`.

## Global Constraints

- Repo: `/home/adrao/Projects/flux-workspace/flux-iso`, branch `trunk`. Never push.
- Commits carry no Claude/AI attribution (no `Co-Authored-By`); commit as `git -c user.name=Rao -c user.email=adrao.dev@gmail.com commit -m "..."`.
- Rust edition 2024 as in `Cargo.toml`; `rustfmt.toml` as is (`max_width = 120`). No new runtime dependencies unless a task says so (none does).
- Every task ends green on `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`.
- Mode: Real only when euid is 0, `/run/archiso` exists and `--dry-run` was not given (`mode::detect`, `src/mode.rs`). `RealExec` is constructed only in `Mode::Real` and only with `--experimental-install` (Task 9). Everything else uses `SimExec`.
- Every command that changes the system goes through `Exec::run` or `Exec::write_file`; no `std::process::Command` outside `engine/exec.rs` and `probe/mod.rs` (read-only probing).
- Secrets (user password, LUKS passphrase, Wi-Fi key) travel only as `Secret`: on a command's stdin or inside a `FileBody` part. Every rendering of a secret — log, transcript, `Debug`, `Display`, error text — is the literal `<oculta>`.
- Values written anywhere (env files, entry names, logs) use serde ids (`"cachyos"`, `"hyprland"`, `"systemd-boot"`), never `label()`. Task 3 adds `fn id(&self) -> &'static str` to the `choice_enum!` types for this.
- Target mount point `/mnt`; partitions addressed as `<stable id>-part<N>` (never kernel names); LUKS mapper names `flux-root` / `flux-home`; ESP 1024 MiB.
- Every user-facing string comes from `src/i18n.rs` (English and Spanish); the engine's log lines are English and not translated. Minimum terminal 80×24.
- Command display in logs and transcripts: `program arg…`, each arg containing anything outside `[A-Za-z0-9_./=:,+@%-]` wrapped in single quotes (`'` → `'\''`), plus ` < <oculta>` when the command has a stdin secret.

## Review Focus

- A step fails halfway (pacstrap, bootctl, a missing ISO file) → the engine stops there, unmounts `/mnt` and closes LUKS (`flux-home` before `flux-root`), the error screen names the step and the log path, and Retry starts again from step 1. (Task 3 cleanup test, Task 8 screen test, Task 9 retry test)
- A secret reaching any text: a failing `cryptsetup`/`chpasswd` whose error is shown, the Wi-Fi profile written in simulation, `Debug` of `Secrets` → always `<oculta>`, never the value. (Task 1 failure-display test, Task 7 whole-transcript scan)
- `lspci` missing or failing, an NVIDIA card newer than the ID table, a pre-Turing card next to an Intel iGPU, an NVIDIA HDMI audio function → "could not check" (no driver, warning), Turing+ by the newer-than-table rule, pre-Turing warning, audio ignored; the warning stays visible at 80×24. (Task 2)
- Wi-Fi SSIDs with spaces, non-ASCII or `/`; a profile with only `PreSharedKey`; a wired-only live system → right iwd file looked up, safe `.nmconnection` file name, nothing written and one log line when there is no key. (Task 6)
- Ctrl+C or a terminal shrunk below 80×24 while installing → the engine keeps running, Ctrl+C only shows a toast, and growing the terminal shows the current progress. (Task 8)

---

### Task 1: Exec, secrets and the log

**Files:**
- Create: `src/engine/mod.rs` (module root: `pub mod exec; pub mod log;` for now), `src/engine/exec.rs`, `src/engine/log.rs`
- Modify: `src/lib.rs` (`pub mod engine;`)
- Test: unit tests in `exec.rs` and `log.rs`

**Interfaces:**
- Produces (`engine::exec`):
  - `pub const HIDDEN: &str = "<oculta>";`
  - `#[derive(Clone)] pub struct Secret(String)` — `Secret::new(impl Into<String>)`, `Secret::expose(&self) -> &str`; `Debug` and `Display` print `<oculta>`; no `Serialize`.
  - `pub enum Part { Text(String), Secret(Secret) }`; `#[derive(Clone)] pub struct FileBody(pub Vec<Part>)` with `FileBody::text(impl Into<String>) -> FileBody`, `FileBody::redacted(&self) -> String` (secrets → `<oculta>`), `FileBody::expose(&self) -> String`.
  - `#[derive(Clone)] pub struct Cmd { pub program: String, pub args: Vec<String>, pub stdin: Option<Secret> }` with `Cmd::new(program: &str, args: &[&str]) -> Cmd`, `Cmd::stdin(self, s: Secret) -> Cmd`, `Cmd::display(&self) -> String` (quoting rule in Global Constraints), `Cmd::key(&self) -> String` (display without the stdin suffix; used to look up canned outputs).
  - `pub enum ExecMode { Real, Simulation }`
  - `pub enum ExecError { Spawn { cmd: String, error: String }, Failed { cmd: String, code: Option<i32> }, Io { path: PathBuf, error: String } }` + `Display`; `cmd` is always `Cmd::display()`.
  - `pub enum Record { Run(String), Query(String), Write { path: PathBuf, mode: u32, content: String } }` (`content` already redacted) with `Record::render(&self) -> String`: `$ <cmd>` / `? <cmd>` / `> <path> (0644)` followed by one `    | <line>` per content line.
  - `pub trait Exec: Send { fn mode(&self) -> ExecMode; fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError>; fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError>; fn write_file(&mut self, path: &Path, mode: u32, body: &FileBody, log: &Log) -> Result<(), ExecError>; fn read(&self, path: &Path) -> Option<String>; fn exists(&self, path: &Path) -> bool; }` — `run` changes the system; `output` is a read-only query (`blkid`, `genfstab`, `efibootmgr -v`, `lsblk`, `iw dev`); `read`/`exists` look at absolute paths.
  - `pub struct RealExec;` — `run` spawns with stdout and stderr piped, streams each line to `log.line` from two reader threads, writes the secret plus nothing else to stdin then closes it; non-zero exit → `Failed`. Logs `$ <display>` before running. `output` logs `? <display>` and returns stdout (non-zero → `Failed`). `write_file` creates parent dirs, opens with the mode (`OpenOptionsExt::mode`), forces it with `set_permissions`, writes `body.expose()`, logs `> <path> (<mode>)` without content. `read`/`exists` use the real filesystem.
  - `pub struct SimExec` — `SimExec::new(root: &Path) -> SimExec`, `.with_outputs(HashMap<String, String>)` (keyed by `Cmd::key()`), `.with_delay(Duration)` (sleep per record; default zero), `.fail_on(prefix: &str)` (any `run` whose display starts with `prefix` returns `Failed { code: Some(1) }` after recording), `records(&self) -> &[Record]`, `transcript(&self) -> String` (records rendered, joined with `\n`). `run`/`output`/`write_file` record and also `log.line` the rendering. `read`/`exists` map an absolute path under `root` (`root.join(path.strip_prefix("/"))`). `output` default when no canned value: `blkid … <dev>` → `SIMULATED-UUID-<file name of dev>`; `genfstab …` → `# simulated: genfstab -U /mnt\n`; anything else → empty string.
- Produces (`engine::log`):
  - `#[derive(Clone)] pub struct Log` (`Arc<Mutex<…>>` inside, `Send + Sync`): `Log::create(path: &Path) -> io::Result<Log>` (parents created, file mode 0600, append), `Log::memory() -> Log` (no path), `Log::memory_as(path: &Path) -> Log` (in memory, but `path()` reports `path`), `Log::on_line(&self, f: impl Fn(&str) + Send + Sync + 'static)` (called for every line), `Log::line(&self, text: &str)` (splits on `\n`, appends each line), `Log::path(&self) -> Option<PathBuf>`, `Log::text(&self) -> String` (everything written so far; for files, read back).

- [ ] **Step 1: Write the failing tests** (`exec.rs`, `log.rs`):
  - `format!("{:?} {}", Secret::new("hunter2"), Secret::new("hunter2"))` == `"<oculta> <oculta>"`.
  - `Cmd::new("cryptsetup", &["open", "--key-file=-", "/dev/x", "flux-root"]).stdin(Secret::new("pw")).display()` == `"cryptsetup open --key-file=- /dev/x flux-root < <oculta>"`; `Cmd::new("efibootmgr", &["--loader", "\\EFI\\GRUB\\grubx64.efi"]).display()` == `"efibootmgr --loader '\\EFI\\GRUB\\grubx64.efi'"`; an arg `it's` displays as `'it'\''s'`.
  - `SimExec`: a `run` of `wipefs --all /dev/x`, an `output` of `blkid -s UUID -o value /dev/disk/by-id/a-part2` (returns `"SIMULATED-UUID-a-part2"`) and a `write_file("/mnt/etc/x", 0o600, FileBody(vec![Part::Text("psk=".into()), Part::Secret(Secret::new("k3y")), Part::Text("\n".into())]))` give `transcript()` == `"$ wipefs --all /dev/x\n? blkid -s UUID -o value /dev/disk/by-id/a-part2\n> /mnt/etc/x (0600)\n    | psk=<oculta>"`; `Log::memory().text()` after it does not contain `k3y`.
  - `SimExec::with_outputs` overrides the default; `fail_on("pacstrap")` makes `run(pacstrap …)` return `Failed` and still records it; `read("/etc/pacman.conf")` on a tempdir root with that file returns its text, `exists("/nope")` is false.
  - `RealExec` (uses `sh`, present everywhere): `run(Cmd::new("sh", &["-c", "read x; test \"$x\" = hunter2"]).stdin(Secret::new("hunter2\n")))` is `Ok`; `run(sh -c "echo out; echo err >&2; exit 3")` → `Failed { code: Some(3) }` and the log contains `out` and `err`; the `Display` of a failing command with a stdin secret contains `<oculta>` and not the secret; `write_file` into a tempdir creates `a/b/f` with mode `0o600` and the exposed content.
  - `Log::create` in a tempdir → file mode `0o600`; `on_line` callback receives `"a"` then `"b"` for `line("a\nb")`; `memory_as("/var/log/x.log").path()` is `Some`.
- [ ] **Step 2: Run** `cargo test engine::` — Expected: FAIL (module missing).
- [ ] **Step 3: Implement** `exec.rs` and `log.rs`.
- [ ] **Step 4: Run** `cargo test engine:: && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): one exec point, secrets and the install log`.

### Task 2: NVIDIA and CPU vendor probe, welcome warning, GPU summary line

**Files:**
- Create: `src/probe/gpu.rs`, `data/nvidia-open-ids.txt`, `tests/fixtures/lspci-nn-turing.txt`, `tests/fixtures/lspci-nn-pascal.txt`, `tests/fixtures/lspci-nn-hybrid.txt`, `tests/fixtures/lspci-nn-amd.txt`
- Modify: `src/probe/mod.rs` (`Inventory` + `collect`), `src/probe/system.rs` (`cpu_vendor`), `src/ui/screens/welcome.rs`, `src/ui/screens/summary.rs`, `src/i18n.rs`, `tests/common/mod.rs` (`fixture_inventory` adds the `lspci -nn` output), every `Inventory { … }` literal (`grep -rn "Inventory {" src tests`)
- Test: unit tests in `gpu.rs`, `system.rs`; `tests/inventory.rs`; `tests/wizard_start.rs` and `tests/wizard_summary.rs` (new cases, updated snapshots)

**Interfaces:**
- Consumes: `Runner`, `Inventory`, `Distro`, `Strings::with_n`, screen helpers `text`, `fit`.
- Produces:
  - `pub enum CpuVendor { Intel, Amd, Other }`; `system::cpu_vendor(cpuinfo: &str) -> CpuVendor` (`vendor_id` `GenuineIntel` / `AuthenticAMD`)
  - `pub struct PciGpu { pub class: u16, pub vendor: u16, pub device: u16, pub name: String }`; `gpu::parse_lspci_nn(text: &str) -> Vec<PciGpu>` — only classes `0300`, `0302`, `0380`; `name` is the text between `": "` and the final ` [vvvv:dddd]`
  - `gpu::NVIDIA_OPEN_IDS: &[u16]` parsed once from `include_str!("../../data/nvidia-open-ids.txt")` (hex per line, `#` comments); `gpu::turing_plus(device: u16) -> bool` = in the table **or** greater than the table's largest id (newer chips get higher ids)
  - `pub enum NvidiaStatus { Absent, Supported(String), PreTuring(String), Unknown(String) }` — the `String` is the display name (`"NVIDIA " + the last [...] of the lspci name`, e.g. `"NVIDIA GeForce RTX 3070"`) or, for `Unknown`, the reason; `gpu::nvidia_status(lspci_nn: io::Result<String>) -> NvidiaStatus`: `Err` → `Unknown(err)`; any vendor `0x10de` with `turing_plus` → `Supported(first such)`; else any `0x10de` → `PreTuring(first)`; else `Absent`
  - `pub enum NvidiaSetup { None, ArchOpen, CachyosChwd }`; `gpu::nvidia_setup(distro: Distro, status: &NvidiaStatus) -> NvidiaSetup` (`Supported` → by distro; anything else → `None`)
  - `Inventory` gains `pub cpu_vendor: CpuVendor` and `pub nvidia: NvidiaStatus`; `probe::collect` runs `lspci -nn` through the runner (separately from the existing `lspci -mm`, which still fills `gpus`)
  - i18n (en / es): `sum_gpu` `"GPU"`/`"GPU"`; `gpu_driver_open` `"driver nvidia-open"`/`"driver nvidia-open"`; `gpu_driver_chwd` `"driver nvidia-open (chwd)"`/`"driver nvidia-open (chwd)"`; `gpu_pre_turing` `"no NVIDIA driver (older than Turing)"`/`"sin driver de NVIDIA (anterior a Turing)"`; `gpu_no_extra` `"no extra driver"`/`"sin driver extra"`; `gpu_unknown` `"could not check (lspci) · no NVIDIA driver"`/`"no se pudo revisar (lspci) · sin driver de NVIDIA"`; `warn_pre_turing` `"▲ {}: older than Turing — installed without an NVIDIA driver; Flux may not start well on this card."`/`"▲ {}: anterior a Turing — se instala sin driver de NVIDIA; Flux puede no arrancar bien en esta placa."`; `warn_gpu_unknown` `"▲ Could not check the graphics card (lspci): no NVIDIA driver will be installed."`/`"▲ No se pudo revisar la placa de video (lspci): no se instala driver de NVIDIA."`

- [ ] **Step 1: Generate the ID table** (NVIDIA's open-module "Compatible GPUs" list, pinned to release `620.85.02`):
  ```bash
  { echo "# PCI device ids supported by NVIDIA's open kernel modules (Turing and later)."
    echo "# Source: NVIDIA/open-gpu-kernel-modules README.md, tag 620.85.02, section Compatible GPUs."
    gh api 'repos/NVIDIA/open-gpu-kernel-modules/contents/README.md?ref=620.85.02' --jq .content | base64 -d \
      | awk '/^## Compatible GPUs/{f=1} f && /^\| .* \| [0-9A-F]{4}/' \
      | sed -E 's/.*\| ([0-9A-F]{4})[ 0-9A-F]*\|$/\1/' | sort -u; } > data/nvidia-open-ids.txt
  ```
  Expected: 299 ids, first `1E02`, last `31C3`.
- [ ] **Step 2: Write the fixtures** (`lspci -nn` format): turing = `01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GA104 [GeForce RTX 3070] [10de:2484] (rev a1)` + `01:00.1 Audio device [0403]: NVIDIA Corporation GA104 High Definition Audio Controller [10de:228b] (rev a1)`; pascal = `01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GP104 [GeForce GTX 1080] [10de:1b80] (rev a1)`; hybrid = `00:02.0 VGA compatible controller [0300]: Intel Corporation CometLake-H GT2 [UHD Graphics] [8086:9bc4] (rev 05)` + `01:00.0 3D controller [0302]: NVIDIA Corporation GA107M [GeForce RTX 3050 Mobile] [10de:25a2] (rev a1)`; amd = `0a:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6800/6800 XT / 6900 XT] [1002:73bf] (rev c1)`. Each file also has a non-GPU line (host bridge, ethernet). `fixture_inventory` maps `"lspci -nn"` to the hybrid fixture.
- [ ] **Step 3: Write the failing tests:**
  - table: `NVIDIA_OPEN_IDS.len() >= 250`, every id `>= 0x1E00`, contains `0x1E04 0x1F82 0x2182 0x2484 0x25A2 0x2684`, not `0x1B80 0x1C82`; `turing_plus(0x3F00)` (newer than the table) is true, `turing_plus(0x1B80)` false.
  - `parse_lspci_nn(turing)` has one entry (the audio function is ignored) with `vendor 0x10de, device 0x2484, class 0x0300`.
  - `nvidia_status`: turing → `Supported("NVIDIA GeForce RTX 3070")`; pascal → `PreTuring("NVIDIA GeForce GTX 1080")`; hybrid → `Supported("NVIDIA GeForce RTX 3050 Mobile")`; amd → `Absent`; `Err(io::Error::other("lspci: not found"))` → `Unknown(_)` — not `Absent`.
  - `nvidia_setup(Arch, Supported)` → `ArchOpen`; `(Cachyos, Supported)` → `CachyosChwd`; `(Arch, PreTuring)` / `Unknown` / `Absent` → `None`.
  - `cpu_vendor` for `GenuineIntel`, `AuthenticAMD`, empty → `Intel`, `Amd`, `Other`; `tests/inventory.rs`: fixture inventory has `nvidia == Supported("NVIDIA GeForce RTX 3050 Mobile")`.
  - Welcome at 80×24 (Spanish) with `nvidia = PreTuring("NVIDIA GeForce GTX 1080")` shows `anterior a Turing` on the line under the checks box and the `▶` start line still visible; with `Unknown` shows `No se pudo revisar`; with `Supported` neither.
  - Summary: a `GPU` row after `Apps` reading `NVIDIA GeForce RTX 3050 Mobile · driver nvidia-open (chwd)` for CachyOS and `… · driver nvidia-open` for Arch; `PreTuring` row in warn with `gpu_pre_turing`; `Absent` shows the first `inv.gpus` short name (as `welcome::short_gpu`) `· sin driver extra`; `Unknown` shows `gpu_unknown` in warn. Enter with the cursor on the GPU row leaves the screen on the Summary (the row belongs to no step).
- [ ] **Step 4: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 5: Implement** `gpu.rs`, `cpu_vendor`, the `Inventory` fields, the welcome line (warn colour, `fit` to the box width, start line moves down one row) and the summary row (a `Row` whose `step` is `StepId::Summary`; `Enter` on such a row does nothing). Re-accept the summary snapshots (`cargo insta review`) — the only change must be the new GPU row.
- [ ] **Step 6: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 7: Commit** `feat(probe): NVIDIA open-driver detection and CPU vendor`.

### Task 3: Engine core, storage steps and finalize

**Files:**
- Create: `src/engine/job.rs`, `src/engine/layout.rs`, `src/engine/steps/mod.rs`, `src/engine/steps/preflight.rs`, `src/engine/steps/storage.rs`, `src/engine/steps/finalize.rs`
- Modify: `src/engine/mod.rs`, `src/plan/mod.rs` (`id()` on `choice_enum!`)
- Test: unit tests in `layout.rs`, `preflight.rs`; `tests/engine_core.rs`

**Interfaces:**
- Consumes: Task 1 (`Exec`, `Cmd`, `Secret`, `FileBody`, `Log`, `SimExec`), `Plan`, `SecretsInput`, `Inventory`, `CpuLevel`, `CpuVendor`, `NvidiaStatus`, `NvidiaSetup`, `gpu::nvidia_setup`.
- Produces (`engine`):
  - `choice_enum!` gains `pub fn id(&self) -> &'static str` equal to the serde string (test: for every variant of the four enums, `serde_json::to_value(v) == id()`).
  - consts `TARGET = "/mnt"`, `LUKS_ROOT = "flux-root"`, `LUKS_HOME = "flux-home"`, `CRYPTTAB_HOME = "home"`, `HOME_KEYFILE = "/etc/cryptsetup-keys.d/home.key"`, `ESP_MIB: u64 = 1024`, `BTRFS_OPTS = "noatime,compress=zstd"`, `INSTALLED_LOG = "/var/log/flux-iso/install.log"`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Step { Preflight, Partition, Encrypt, Format, Mount, Repositories, Packages, Fstab, System, Users, Bootloader, Keyboard, Flux, Finalize }` with `const ALL: [Step; 14]`, `fn id(self) -> &'static str` (`"preflight"` … `"finalize"`), `fn index(self) -> usize`, `fn weight(self) -> u32` (`Packages` 6, `Repositories` 2, others 1)
  - `pub struct Facts { pub root: bool, pub live_iso: bool, pub uefi: bool, pub online: bool, pub path: String }`
  - `pub struct Ctx { pub plan: Plan, pub cpu_level: CpuLevel, pub cpu_vendor: CpuVendor, pub nvidia: NvidiaSetup, pub flux_dir: PathBuf, pub firstboot_dir: PathBuf, pub facts: Facts }`; `Ctx::new(plan: Plan, inv: &Inventory, flux_dir: PathBuf, firstboot_dir: PathBuf, facts: Facts) -> Ctx` (computes `nvidia` with `nvidia_setup`)
  - `pub struct Secrets { pub password: Secret, pub passphrase: Option<Secret> }`; `Secrets::from_input(plan: &Plan, s: &SecretsInput) -> Secrets` (`passphrase` only when `plan.encrypt`)
  - `pub struct Failure { pub step: Step, pub error: String }`; `pub enum Progress { Started(Step), Line(String), Finished(Step, Duration), Failed(Failure), Done(Duration) }`
  - `pub fn run(ctx: &Ctx, secrets: &Secrets, exec: &mut dyn Exec, log: &Log, tx: Option<&Sender<Progress>>) -> Result<(), Failure>` — for each step: log `== [n/14] <id> ==`, send `Started`, call it, send `Finished`; on the first error log `Step <id> failed: <error>`, run `cleanup`, send `Failed`, return `Err`; at the end send `Done(total)`
  - `pub fn spawn(ctx: Ctx, secrets: Secrets, exec: Box<dyn Exec>, log: Log) -> Receiver<Progress>` — thread; `log.on_line` forwards `Progress::Line`
  - `pub fn simulate(ctx: &Ctx, secrets: &Secrets, sim_root: &Path, outputs: HashMap<String, String>) -> (Result<(), Failure>, String)` — `SimExec` + `Log::memory_as("/var/log/flux-iso/install.log")`; returns the transcript
  - `job.rs`: `pub struct StepError(pub String)` (+ `From<ExecError>`), `pub type StepResult = Result<(), StepError>`, `pub struct Job<'a> { pub ctx: &'a Ctx, pub secrets: &'a Secrets, pub exec: &'a mut dyn Exec, pub log: &'a Log, pub erased_partuuids: Vec<String> }` with `sim(&self) -> bool`, `run(&mut self, program: &str, args: &[&str]) -> StepResult`, `run_cmd(&mut self, cmd: Cmd) -> StepResult`, `chroot(&mut self, args: &[&str]) -> StepResult` (`arch-chroot /mnt …`), `write(&mut self, target_path: &str, mode: u32, body: FileBody) -> StepResult` (prefixes `/mnt`), `write_live(&mut self, path: &str, mode: u32, body: FileBody) -> StepResult`, `output(&mut self, program: &str, args: &[&str]) -> Result<String, StepError>`, `read(&self, path: &str) -> Option<String>`, `exists(&self, path: &str) -> bool`, `uuid(&mut self, dev: &str) -> Result<String, StepError>` (`blkid -s UUID -o value <dev>`, trimmed, empty → error), `wait_for(&mut self, path: &str) -> StepResult` (sim: no-op; real: up to 20 × (`udevadm settle --timeout=2` + 0.5 s)), `note(&self, line: &str)`
  - `layout.rs`: `part(disk: &DiskId, n: u8) -> String` (`"<id>-part<n>"`), `end_spec(root_size_gib: Option<u64>) -> String` (`"0"` / `"+<n>G"`), `btrfs_subvolumes(home_disk: bool) -> Vec<(&'static str, &'static str)>` (`@ /`, `@home /home` (omitted with a home disk), `@log /var/log`, `@pkg /var/cache/pacman/pkg`, `@snapshots /.snapshots`), `root_device(plan) -> String` (`/dev/mapper/flux-root` or `part(system, 2)`), `home_device(plan) -> Option<String>`
  - `steps/mod.rs`: `pub fn step_fn(step: Step) -> fn(&mut Job) -> StepResult`; steps of later tasks map to a private `pending` that logs `"<id>: not built yet"` and returns `Ok` — Tasks 4–6 replace their arms
  - `preflight::problems(ctx: &Ctx, has_command: &dyn Fn(&str) -> bool) -> Vec<String>`, `preflight::on_path(path_var: &str, name: &str) -> bool`

- [ ] **Step 1: Write the failing tests:**
  - `layout`: `end_spec(None) == "0"`, `end_spec(Some(100)) == "+100G"`; `btrfs_subvolumes(true)` has no `@home`.
  - `preflight::problems` with all facts false and `has_command = |_| false` lists `not running as root`, `not running from the live ISO (/run/archiso missing)`, `the system did not boot in UEFI mode`, `no network connection`, and `missing command: X` for `wipefs sgdisk partprobe udevadm mkfs.fat pacstrap genfstab arch-chroot blkid mount umount efibootmgr lsblk`, plus `mkfs.btrfs btrfs` (btrfs) or `mkfs.ext4` (ext4), `cryptsetup` when encrypted, `pacman-key pacman` for CachyOS.
  - `tests/engine_core.rs` (plan CachyOS, btrfs, LUKS, home on the SATA disk, `root_size_gib: None`; `Secrets` with password `hunter2-secret`, passphrase `luks-passphrase-1`; `simulate` over a tempdir root): the transcript contains, in this order, `? lsblk -nro PARTUUID <sys>`, `$ wipefs --all --force <sys>`, `$ sgdisk --zap-all <sys>`, `$ sgdisk --new=1:0:+1024M --typecode=1:ef00 --change-name=1:EFI --new=2:0:0 --typecode=2:8309 --change-name=2:root <sys>`, `$ partprobe <sys>`, `$ udevadm settle`, the same for the home disk ending in `$ sgdisk --new=1:0:0 --typecode=1:8309 --change-name=1:home <home>`, `$ cryptsetup luksFormat --type luks2 --batch-mode --key-file=- <sys>-part2 < <oculta>`, `$ cryptsetup open --key-file=- <sys>-part2 flux-root < <oculta>`, the same for `<home>-part1` / `flux-home`, `$ mkfs.fat -F 32 -n EFI <sys>-part1`, `$ mkfs.btrfs -f -L root /dev/mapper/flux-root`, `$ mkfs.btrfs -f -L home /dev/mapper/flux-home`, `$ mount /dev/mapper/flux-root /mnt`, four `$ btrfs subvolume create /mnt/@…` (no `@home`), `$ umount /mnt`, `$ mount --mkdir -o subvol=@,noatime,compress=zstd /dev/mapper/flux-root /mnt`, … `$ mount --mkdir -o fmask=0077,dmask=0077 <sys>-part1 /mnt/boot`, `$ mount --mkdir -o noatime,compress=zstd /dev/mapper/flux-home /mnt/home`; then finalize: `$ install -D -m 0600 /var/log/flux-iso/install.log /mnt/var/log/flux-iso/install.log`, `$ umount -R /mnt`, `$ cryptsetup close flux-home`, `$ cryptsetup close flux-root`. Unencrypted ext4 with `root_size_gib: Some(100)`: `--new=2:0:+100G --typecode=2:8300`, `$ mkfs.ext4 -F -L root <sys>-part2`, no `cryptsetup`, no `btrfs`.
  - Failure: `SimExec::fail_on("mkfs.btrfs")` → `run` returns `Err(Failure { step: Format, .. })`; no `$ mount` record; the last three records are `$ umount -R /mnt`, `$ cryptsetup close flux-home`, `$ cryptsetup close flux-root`; the channel delivered `Started(Preflight)` first and `Failed(..)` last, with no `Done`.
  - Preflight in simulation with every fact false still continues (log contains `Simulation: continuing despite the problems above.`) and records `$ timedatectl set-ntp true`; a `Ctx` whose facts say real-mode problems run with a `SimExec` reporting `ExecMode::Real` (test-only stub wrapping `SimExec`) fails at `Preflight`.
  - `format!("{:?}", secrets)` and the whole transcript contain neither secret.
- [ ] **Step 2: Run** `cargo test --test engine_core && cargo test engine::` — Expected: FAIL.
- [ ] **Step 3: Implement** `job.rs`, `layout.rs`, the run loop, `cleanup` (sim: record all three; real: `umount -R /mnt` only when `/proc/mounts` has ` /mnt `, each `cryptsetup close` only when `/dev/mapper/<name>` exists; errors ignored, logged), preflight (real: any problem → `StepError` with the problems joined by `; `; both modes then `timedatectl set-ntp true`, failure only logged), partition (record lowercase PARTUUIDs from `lsblk -nro PARTUUID <disk>` into `job.erased_partuuids` before wiping; `wait_for` each new partition), encrypt (skipped with a log line when not encrypted), format, mount, finalize (copy the log when `log.path()` is `Some`, else log `no log file to copy`) — porting `modules/omi/installation/{engine,preflight,storage,finish}.sh`.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): step runner, storage steps and finalize`.

### Task 4: Distros, repositories, packages and fstab

**Files:**
- Create: `src/distro/mod.rs`, `src/distro/pacman_conf.rs`, `src/distro/cachyos.rs`, `src/engine/steps/base.rs`
- Modify: `src/lib.rs` (`pub mod distro;`), `src/engine/steps/mod.rs` (arms for `Repositories`, `Packages`, `Fstab`)
- Test: unit tests in `pacman_conf.rs`, `cachyos.rs`, `base.rs`; `tests/engine_core.rs` (new cases); fixture `tests/fixtures/root/etc/pacman.conf` (Arch's stock file trimmed to `[options]` with `Architecture = auto`, `[core]` and `[extra]` with `Include = /etc/pacman.d/mirrorlist`)

**Interfaces:**
- Consumes: `Job`, `Ctx`, `Step`, `NvidiaSetup`, `CpuLevel`, `CpuVendor`, `Compositor`, `Filesystem`, `Bootloader`.
- Produces:
  - `distro::kernel(d: Distro) -> &'static str` (`"linux"` / `"linux-cachyos"`); `distro::base_packages(d) -> &'static [&'static str]` — Arch `base linux linux-firmware sudo networkmanager nano man-db`; CachyOS `base linux-cachyos linux-firmware sudo networkmanager nano man-db cachyos-keyring cachyos-mirrorlist cachyos-v3-mirrorlist cachyos-v4-mirrorlist cachyos-settings`; `distro::host_keyring(d) -> bool` (CachyOS `true`: `pacstrap` without `-K` copies the live keyring holding the CachyOS key; Arch `false`: `pacstrap -K`); `distro::compositor_package(c: Compositor) -> Option<&'static str>` (`hyprland`, `niri`, `sway`; Mango and Umbriel `None` — Flux installs them at first boot); `distro::FIRSTBOOT_PACKAGES = ["cage", "foot", "git", "ttf-iosevka-nerd"]`
  - `pacman_conf::BEGIN = "# BEGIN flux-iso repositories"`, `END = "# END flux-iso repositories"`; `with_repos(conf: &str, block: &str) -> Result<String, String>` (block between markers right before the first `[core]`; an earlier block, and the blank line after it, replaced; no `[core]` → `Err`); `with_architecture(conf: &str, arch: &str) -> Result<String, String>` (first `Architecture =` line of `[options]`, commented or not, replaced by `Architecture = <arch>`; without one, added right after `[options]`; no `[options]` → `Err`) — port of `omi::pacman::with_repos` / `with_architecture` in `modules/omi/installation/helpers.sh`
  - `cachyos::KEY = "F3B607488DB35A47"`, `KEYSERVER = "keyserver.ubuntu.com"`, `BOOTSTRAP_SERVER = "https://mirror.cachyos.org/repo/$arch/$repo"`, `BOOTSTRAP_PACKAGES = ["cachyos-keyring", "cachyos-mirrorlist", "cachyos-v3-mirrorlist", "cachyos-v4-mirrorlist"]`; `repo_block(level: CpuLevel) -> String`; `architectures(level) -> &'static str` (`V4` `"x86_64 x86_64_v3 x86_64_v4"`, `V3` `"x86_64 x86_64_v3"`, `X86_64` `"auto"`); `config_for(conf: &str, level) -> Result<String, String>`
  - `base::packages(ctx: &Ctx) -> Vec<String>` — in order, deduplicated: base list; `dosfstools`; `e2fsprogs` or `btrfs-progs`; `grub efibootmgr` for GRUB; `intel-ucode` / `amd-ucode` / nothing by vendor; `nvidia-open nvidia-utils` for `ArchOpen`, `chwd` for `CachyosChwd`; the compositor package; `sddm` (installed, not enabled — Flux enables it); `FIRSTBOOT_PACKAGES`
  - steps `repositories`, `packages`, `fstab`

- [ ] **Step 1: Write the failing tests:**
  - `repo_block(V3)` == `"[cachyos-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos-core-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos-extra-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos]\nInclude = /etc/pacman.d/cachyos-mirrorlist\n"`; `V4` uses `-v4` names and `cachyos-v4-mirrorlist`; `X86_64` is only the `[cachyos]` section.
  - `with_repos` on the fixture puts `BEGIN` on the line before `[core]`; applying it twice with different blocks leaves one `BEGIN`, the second block, and no doubled blank line; a conf without `[core]` → `Err`.
  - `with_architecture` replaces `Architecture = auto` and `#Architecture = auto`; adds the line after `[options]` when absent; leaves an `Architecture` line in another section alone; no `[options]` → `Err`.
  - `packages`: Arch/ext4/systemd-boot/Intel/Sway/no NVIDIA == `["base","linux","linux-firmware","sudo","networkmanager","nano","man-db","dosfstools","e2fsprogs","intel-ucode","sway","sddm","cage","foot","git","ttf-iosevka-nerd"]`; CachyOS/btrfs/GRUB/AMD/Mango/`CachyosChwd` contains `btrfs-progs grub efibootmgr amd-ucode chwd` and neither `nvidia-open` nor any Mango package; Arch with `ArchOpen` contains `nvidia-open nvidia-utils`; `CpuVendor::Other` adds no microcode.
  - `tests/engine_core.rs`, CachyOS V3 with `CachyosChwd` over the fixture root: `$ pacman-key --recv-keys F3B607488DB35A47 --keyserver keyserver.ubuntu.com`, `$ pacman-key --lsign-key F3B607488DB35A47`, `> /etc/pacman.conf (0644)` with `Server = https://mirror.cachyos.org/repo/$arch/$repo`, `$ pacman -Sy --noconfirm --needed cachyos-keyring cachyos-mirrorlist cachyos-v3-mirrorlist cachyos-v4-mirrorlist`, a second `> /etc/pacman.conf (0644)` with `[cachyos-v3]` and `Architecture = x86_64 x86_64_v3`, `$ pacman -Sy`; then `$ pacstrap /mnt base linux-cachyos …` (no `-K`), `> /mnt/etc/pacman.conf (0644)` with the same sections, `$ arch-chroot /mnt pacman-key --populate archlinux cachyos`, `$ arch-chroot /mnt chwd -a`; then `? genfstab -U /mnt` and `> /mnt/etc/fstab (0644)`. Arch: no `pacman-key`, `$ pacstrap -K /mnt base linux …`, no `chwd`. A root without `etc/pacman.conf` makes CachyOS fail at `Repositories`.
- [ ] **Step 2: Run** `cargo test distro:: && cargo test --test engine_core` — Expected: FAIL.
- [ ] **Step 3: Implement** the three distro files and `base.rs`, porting `modules/omi/distros/cachyos/distro.sh` (`configure_repos`, `post_install` → done at the end of `packages`, before `chwd -a`) and `modules/omi/installation/base.sh`. `packages` reads `/mnt/etc/pacman.conf` and, in simulation only, falls back to the live `/etc/pacman.conf`. `fstab` in real mode errors when `genfstab` prints nothing.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): CachyOS repositories, packages and fstab`.

### Task 5: System, users, bootloader and keyboard

**Files:**
- Create: `src/engine/steps/system.rs` (steps 9 and 10), `src/engine/steps/boot.rs`, `src/engine/steps/keyboard.rs`
- Modify: `src/engine/layout.rs`, `src/engine/steps/mod.rs` (arms for `System`, `Users`, `Bootloader`, `Keyboard`)
- Test: unit tests in `layout.rs`, `boot.rs`, `keyboard.rs`; `tests/engine_core.rs` (new cases); fixture `tests/fixtures/root/usr/share/systemd/kbd-model-map` (header comment plus the real lines for `us`, `es`, `la-latin1`)

**Interfaces:**
- Consumes: `Job`, `Ctx`, `layout::{part, root_device, home_device}`, `distro::kernel`, `NvidiaSetup`, consts from Task 3.
- Produces:
  - `layout::LUKS_HOOKS = "base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck"`; `layout::mkinitcpio_dropin(encrypt: bool, arch_nvidia: bool) -> Option<String>` — `None` when neither; encrypted: `HOOKS=(<LUKS_HOOKS>)`; Arch NVIDIA adds `MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)` and drops `kms` from the hooks (unencrypted NVIDIA hooks: `base udev autodetect microcode modconf keyboard keymap consolefont block filesystems fsck`); written to `/etc/mkinitcpio.conf.d/flux-iso.conf`
  - `pub enum RootRef { Uuid(String), Luks(String) }`; `layout::cmdline(fs: Filesystem, root: &RootRef, modeset: bool) -> String`; `layout::grub_cmdline_linux(luks_uuid: Option<&str>, modeset: bool) -> String`
  - `boot::stale_entries(efibootmgr_v: &str, erased: &[String]) -> Vec<String>` (the 4-hex `BootXXXX` numbers whose line contains an erased PARTUUID, case-insensitive)
  - `pub struct Xkb { pub layout: String, pub model: String, pub variant: Option<String>, pub options: Option<String> }`; `keyboard::xkb_for(map: &str, keymap: &str) -> Option<Xkb>` (`-` → `None`); `keyboard::xorg_conf(x: &Xkb) -> String` (OMI's format, header `# Keyboard layout chosen in flux-iso, in the format systemd-localed writes.` / `# Change it with: localectl set-x11-keymap <layout>`)

- [ ] **Step 1: Write the failing tests:**
  - `cmdline(Ext4, &Uuid("abc"), false)` == `"root=UUID=abc rw"`; `cmdline(Btrfs, &Luks("L"), false)` == `"rd.luks.name=L=flux-root root=/dev/mapper/flux-root rootflags=subvol=@ rw"`; with `modeset` the line ends in ` rw nvidia_drm.modeset=1`; `grub_cmdline_linux(Some("L"), true)` == `"rd.luks.name=L=flux-root nvidia_drm.modeset=1"`, `(None, false)` == `""`.
  - `mkinitcpio_dropin(false, false)` is `None`; `(true, false)` == `"HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck)\n"`; `(true, true)` starts with `MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\n` and its HOOKS have no `kms`.
  - `stale_entries` on an `efibootmgr -v` text with `Boot0001* Arch Linux HD(1,GPT,0A1B…)` and `Boot0003* Windows HD(1,GPT,FFEE…)` with erased `["0a1b…"]` → `["0001"]`.
  - `xkb_for(fixture, "la-latin1")` == `Xkb { layout: "latam", model: "pc105", variant: None, options: Some("terminate:ctrl_alt_bksp") }`; unknown keymap → `None`; `xorg_conf` contains `Option "XkbLayout" "latam"` and no `XkbVariant` line.
  - `tests/engine_core.rs`, Arch ext4 systemd-boot unencrypted, locale `es_AR.UTF-8`, keymap `la-latin1`: `$ arch-chroot /mnt ln -sf /usr/share/zoneinfo/America/Argentina/Buenos_Aires /etc/localtime`, `$ arch-chroot /mnt hwclock --systohc`, `> /mnt/etc/locale.gen (0644)` = `es_AR.UTF-8 UTF-8` + `en_US.UTF-8 UTF-8`, `$ arch-chroot /mnt locale-gen`, `locale.conf` `LANG=es_AR.UTF-8`, `vconsole.conf` `KEYMAP=la-latin1`, `hostname`, `hosts` (`127.0.0.1 localhost` / `::1 localhost` / `127.0.1.1 flux-pc.localdomain flux-pc`), no `flux-iso.conf` dropin, `$ arch-chroot /mnt mkinitcpio -P`, `$ arch-chroot /mnt systemctl enable NetworkManager.service fstrim.timer`; users: `$ arch-chroot /mnt useradd -m -G wheel -s /bin/bash adrao`, `$ arch-chroot /mnt chpasswd < <oculta>`, `$ arch-chroot /mnt passwd -l root`, `> /mnt/etc/sudoers.d/10-wheel (0440)` = `%wheel ALL=(ALL:ALL) ALL`, `$ arch-chroot /mnt visudo -cf /etc/sudoers.d/10-wheel`; bootloader: `? efibootmgr -v`, `$ arch-chroot /mnt bootctl install --variables=no`, `$ efibootmgr --create --disk <sys> --part 1 --label 'Arch Linux' --loader '\EFI\systemd\systemd-bootx64.efi'`, `loader.conf` = `default arch.conf` / `timeout 3` / `console-mode max` / `editor no`, `> /mnt/boot/loader/entries/arch.conf (0644)` = `title   Arch Linux` / `linux   /vmlinuz-linux` / `initrd  /initramfs-linux.img` / `options root=UUID=SIMULATED-UUID-<id tail>-part2 rw`; keyboard: `> /mnt/etc/X11/xorg.conf.d/00-keyboard.conf (0644)`.
  - CachyOS btrfs LUKS GRUB with a home disk: the dropin with LUKS hooks; home unlock (`$ install -d -m 0700 /mnt/etc/cryptsetup-keys.d`, `$ install -m 0400 /dev/null /mnt/etc/cryptsetup-keys.d/home.key`, `$ dd if=/dev/urandom of=/mnt/etc/cryptsetup-keys.d/home.key bs=64 count=1 iflag=fullblock conv=notrunc status=none`, `$ cryptsetup luksAddKey --key-file=- <home>-part1 /mnt/etc/cryptsetup-keys.d/home.key < <oculta>`, `> /mnt/etc/crypttab (0600)` = `home UUID=SIMULATED-UUID-<home tail>-part1 /etc/cryptsetup-keys.d/home.key luks`); GRUB: `$ arch-chroot /mnt grub-install --target=x86_64-efi --efi-directory=/boot --bootloader-id=GRUB --no-nvram`, `efibootmgr … --label CachyOS --loader '\EFI\GRUB\grubx64.efi'`, `$ arch-chroot /mnt sed -i -e 's|^GRUB_CMDLINE_LINUX=.*|GRUB_CMDLINE_LINUX="rd.luks.name=SIMULATED-UUID-<sys tail>-part2=flux-root"|' /etc/default/grub`, `$ arch-chroot /mnt grub-mkconfig -o /boot/grub/grub.cfg`.
  - Arch with `ArchOpen`, systemd-boot: entry `options` ends in `rw nvidia_drm.modeset=1`; the dropin has `MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)` and is written before `mkinitcpio -P`.
  - A canned `efibootmgr -v` listing an erased PARTUUID (from a canned `lsblk -nro PARTUUID <sys>`) produces `$ efibootmgr --bootnum 0001 --delete-bootnum` before the new entry.
- [ ] **Step 2: Run** `cargo test engine:: && cargo test --test engine_core` — Expected: FAIL.
- [ ] **Step 3: Implement** porting `modules/omi/installation/{system,bootloader,keyboard}.sh`, with these differences: `chpasswd` (not `-e`) gets `<user>:<password>\n` as its stdin `Secret`; the entry file is `<distro id>.conf`; the loader and the GRUB line add `nvidia_drm.modeset=1` for `ArchOpen` only (CachyOS's `chwd` sets up its own driver); a failed `--delete-bootnum` is only logged. Keyboard reads `/mnt/usr/share/systemd/kbd-model-map`, falling back to the live file in simulation; an unknown keymap logs a warning and writes nothing.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): system, user, boot loader and keyboard steps`.

### Task 6: Step 13 — Flux, first boot and Wi-Fi

Fixed contract with the ISO plan: the live system has `/usr/share/flux-iso/flux/` (pinned Flux clone with `.git`) and `/usr/share/flux-iso/firstboot/` holding `flux-firstboot` (script) and `flux-firstboot.service`. Do not plan or build the ISO side.

**Files:**
- Create: `src/engine/steps/flux.rs`, `src/engine/wifi.rs`, fixtures `tests/fixtures/root/usr/share/flux-iso/flux/install.sh` (empty), `tests/fixtures/root/usr/share/flux-iso/firstboot/flux-firstboot` (`#!/bin/sh` placeholder), `tests/fixtures/root/usr/share/flux-iso/firstboot/flux-firstboot.service` (placeholder unit), `tests/fixtures/root/var/lib/iwd/HomeNet.psk` (`[Security]\nPassphrase=correct horse battery\n`), `tests/fixtures/iw-dev.txt`
- Modify: `src/cli.rs` (`--firstboot-dir DIR`, `Options::firstboot_dir`, default `/usr/share/flux-iso/firstboot`, USAGE line), `src/engine/steps/mod.rs` (arm for `Flux`), `src/engine/mod.rs` (`pub mod wifi;`)
- Test: unit tests in `wifi.rs`, `flux.rs`, `cli.rs`; `tests/engine_core.rs` (new cases)

**Interfaces:**
- Consumes: `Job`, `Ctx` (`flux_dir`, `firstboot_dir`, `plan.username`, `plan.compositor`, `plan.optional_pkgs`), `Secret`, `Part`, `FileBody`, `Compositor::id`.
- Produces:
  - consts `CLONE_DEST = ".cache/flux-installer"` (under `/home/<user>`), `FIRSTBOOT_SCRIPT = "flux-firstboot"`, `FIRSTBOOT_UNIT = "flux-firstboot.service"`, `FIRSTBOOT_ENV = "/etc/flux-iso/firstboot.env"`
  - `flux::firstboot_env(user: &str, compositor: Compositor, pkgs: &[String]) -> Result<String, StepError>` → `FLUX_USER=<user>\nFLUX_COMPOSITORS=<compositor id>\nFLUX_OPTIONAL_PKGS="<pkgs joined by space>"\n`; a package name outside `[a-z0-9@._+-]` → `Err`
  - `wifi::connected_ssid(iw_dev: &str) -> Option<String>` (first `ssid <name>` line of `iw dev`; the rest of the line is the name; `\xNN` escapes decoded as UTF-8); `wifi::iwd_file_name(ssid: &str) -> String` (the ssid when it is only `[A-Za-z0-9_-]`, else `=` + lowercase hex of its bytes; `.psk` appended by the caller); `wifi::iwd_passphrase(profile: &str) -> Option<Secret>` (`Passphrase=` in `[Security]`, else `PreSharedKey=`); `wifi::nm_file_name(ssid: &str) -> String` (`/` and control chars → `_`, a leading `.` → `_`); `wifi::nm_profile(ssid: &str, psk: Secret) -> FileBody` — `[connection]` `id=<ssid>` `type=wifi` `autoconnect=true`, `[wifi]` `mode=infrastructure` `ssid=<ssid>`, `[wifi-security]` `key-mgmt=wpa-psk` `psk=<secret part>`, `[ipv4]` `method=auto`, `[ipv6]` `method=auto`

- [ ] **Step 1: Write the failing tests:**
  - `firstboot_env("adrao", Compositor::Hyprland, &["zen-browser-bin".into(), "glab".into()])` == `"FLUX_USER=adrao\nFLUX_COMPOSITORS=hyprland\nFLUX_OPTIONAL_PKGS=\"zen-browser-bin glab\"\n"`; empty list → `FLUX_OPTIONAL_PKGS=""`; a name `a"b` or `$(x)` → `Err`.
  - `connected_ssid` on the fixture (`phy#0` / `\tInterface wlan0` / `\t\tssid HomeNet` / `\t\ttype managed`) == `Some("HomeNet")`; `\t\tssid My Net` → `"My Net"`; `\t\tssid Caf\xc3\xa9` → `"Café"`; no `ssid` line (wired only) → `None`.
  - `iwd_file_name("HomeNet") == "HomeNet"`, `iwd_file_name("My Net") == "=4d79204e6574"`; `iwd_passphrase` reads `Passphrase=`, falls back to `PreSharedKey=`, `None` for a profile with neither; `nm_file_name("a/b") == "a_b"`, `nm_file_name(".x") == "_x"`.
  - `tests/engine_core.rs` (fixture root, user `adrao`, Hyprland, `["zen-browser-bin","glab"]`, canned `iw dev` from the fixture): in order `$ arch-chroot /mnt install -d -o adrao -g adrao -m 0755 /home/adrao/.cache`, `$ cp -a /usr/share/flux-iso/flux /mnt/home/adrao/.cache/flux-installer`, `$ arch-chroot /mnt chown -R adrao:adrao /home/adrao/.cache/flux-installer`, `$ install -D -m 0755 /usr/share/flux-iso/firstboot/flux-firstboot /mnt/usr/local/bin/flux-firstboot`, `$ install -D -m 0644 /usr/share/flux-iso/firstboot/flux-firstboot.service /mnt/etc/systemd/system/flux-firstboot.service`, `> /mnt/etc/flux-iso/firstboot.env (0644)` with the three lines, `$ arch-chroot /mnt systemctl enable flux-firstboot.service`, `> /mnt/etc/NetworkManager/system-connections/HomeNet.nmconnection (0600)` with `psk=<oculta>`; the transcript and the log never contain `correct horse battery`.
  - Same run over an empty tempdir root (paths missing): the step still succeeds in simulation, records the same commands, and the log says each missing path; without a canned `iw dev` no `.nmconnection` is written and the log says `no Wi-Fi network to copy`. With an SSID but no `.psk` file: nothing written, log line `no saved Wi-Fi key for <ssid>`.
  - Real mode (the `ExecMode::Real` stub from Task 3) with `flux_dir` missing → `Err(Failure { step: Flux, .. })` naming the path.
  - `cli`: `--firstboot-dir /f` sets it; default is `/usr/share/flux-iso/firstboot`.
- [ ] **Step 2: Run** `cargo test engine:: cli:: && cargo test --test engine_core` — Expected: FAIL.
- [ ] **Step 3: Implement** `wifi.rs`, `flux.rs` and the CLI flag. The Wi-Fi part reads `/var/lib/iwd/<iwd_file_name>.psk` through `job.read` (live system) and writes with `job.write`, so the key only ever lives in a `Secret`.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): prepare Flux's first boot and copy the Wi-Fi network`.

### Task 7: Golden transcripts for example plans

**Files:**
- Create: `tests/engine_golden.rs`, `tests/snapshots/engine_golden__*.snap` (accepted with `cargo insta review`)
- Modify: `src/engine/steps/mod.rs` (remove `pending`; every arm is a real step by now)
- Test: `tests/engine_golden.rs`

**Interfaces:**
- Consumes: `engine::simulate`, `Ctx`, `Facts`, `Secrets`, `Plan`, `CpuLevel`, `CpuVendor`, `NvidiaSetup`, the fixture root (`tests/fixtures/root`, now with `etc/pacman.conf`, `usr/share/systemd/kbd-model-map`, `usr/share/flux-iso/…`, `var/lib/iwd/HomeNet.psk`) and `tests/fixtures/iw-dev.txt`.

- [ ] **Step 1: Write the tests** — one `insta::assert_snapshot!` of the full `simulate` transcript per plan (system disk `/dev/disk/by-id/nvme-Samsung_SSD_980_PRO_2TB_S69ENX0T`, home disk `/dev/disk/by-id/ata-WDC_WD40EFRX-68N32N0_WD-WCC7K1`, user `adrao`, host `flux-pc`, password `hunter2-secret`, passphrase `luks-passphrase-1`, `Facts` all true, `flux_dir`/`firstboot_dir` at their defaults):
  - `arch_ext4_plain_systemd_boot`: Arch, `en_US.UTF-8`, `us`, `UTC`, ext4, no LUKS, systemd-boot, Sway, no apps, `V3`, Intel, `NvidiaSetup::None`, no `iw dev` output.
  - `cachyos_btrfs_luks_grub_home`: CachyOS, `es_AR.UTF-8`, `la-latin1`, `America/Argentina/Buenos_Aires`, home disk, btrfs, LUKS, GRUB, Hyprland, `["zen-browser-bin","glab"]`, `V3`, AMD, `CachyosChwd`, `iw dev` from the fixture.
  - `cachyos_v4`: CachyOS, btrfs, no LUKS, systemd-boot, Niri, `V4`, Intel, `NvidiaSetup::None`.
  - `arch_root_size_nvidia`: Arch, btrfs, no LUKS, systemd-boot, `root_size_gib: Some(100)`, Hyprland, AMD, `ArchOpen`.
  - `no_secret_in_any_transcript`: for all four, the transcript contains none of `hunter2-secret`, `luks-passphrase-1`, `correct horse battery`, and contains `<oculta>` at least once.
  - `steps_run_in_order`: in every transcript the first `$ wipefs` comes after `$ timedatectl set-ntp true`, `pacstrap` after the last `mount`, `bootctl`/`grub-install` after `useradd`, the last record is `$ umount -R /mnt` or a `cryptsetup close`.
- [ ] **Step 2: Run** `cargo test --test engine_golden` — Expected: new snapshots pending.
- [ ] **Step 3: Review** each `.snap.new` by eye against OMI's step table in `docs/omi.md` ("Installation", "Boot entries", "Distributions") and the spec's "Motor de instalación" list; fix the engine (not the snapshot) for anything that differs without a reason in Tasks 3–6. Accept with `cargo insta review`.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `test(engine): reference transcripts for four example plans`.

### Task 8: Install, error and final screens

**Files:**
- Create: `src/ui/screens/install.rs` (`Installing` and `Failed`), `src/ui/screens/done.rs`
- Modify: `src/ui/app.rs`, `src/ui/screens/mod.rs`, `src/ui/widgets.rs` (`comet_bar`), `src/i18n.rs`, `tests/common/mod.rs` (`fixture_plan()`)
- Test: `tests/install_screens.rs`

**Interfaces:**
- Consumes: `engine::{Step, Progress, Failure}`, widgets `header`, `progress_bar`, `key_bar`, `fit`, `too_small`, `Theme`, palette, `leave.rs`-style modal, `Strings::with_n`, `Strings::step_of`.
- Produces:
  - `Screen` gains `Installing`, `Failed`, `Done`; `Outcome` gains `Retry` and `Reboot`
  - `App` gains `pub install: install::State` and `pub allow_real_install: bool` (default `false`; used in Task 9) and the methods `App::begin_install(&mut self, log_path: Option<PathBuf>)` (resets `install`, screen `Installing`), `App::on_progress(&mut self, p: Progress)` (works on any screen size; `Failed` → screen `Failed`, `Done` → screen `Done`), `App::tick(&mut self, elapsed: Duration)` (header clock; spinner frame = `elapsed_ms / 80 % 10`)
  - `install::State { steps: [StepState; 14], current: Option<Step>, tail: VecDeque<String> /* last 500 lines */, log_path: Option<PathBuf>, failure: Option<Failure>, total: Option<Duration>, elapsed: Duration, show_log: bool, scroll: usize, button: usize, confirm_reboot: bool }`; `enum StepState { Pending, Running, Done(Duration), Failed }`; `install::ratio(&State) -> f32` (sum of `Step::weight` of done steps / 19)
  - `widgets::comet_bar(area, buf, theme, tick: usize)` — a 6-cell cyan→violet segment moving over a `─` track (the "step" bar, which has no real fraction)
  - `install::mmss(d: Duration) -> String` (`0:02`, `12:30`, `1:02:03`)
  - `tests/common::fixture_plan() -> Plan` — CachyOS, `es_AR.UTF-8`, `la-latin1`, Buenos Aires, NVMe + SATA home from the fixture inventory, btrfs, LUKS, systemd-boot, `flux-pc`/`adrao`, Hyprland, one app from the fixture catalog
  - i18n (en / es): `install_steps: [&str; 14]` = `Checking the system`/`Revisando el sistema`, `Partitioning the disks`/`Particionando los discos`, `Encrypting`/`Cifrando`, `Creating file systems`/`Creando sistemas de archivos`, `Mounting file systems`/`Montando sistemas de archivos`, `Preparing repositories`/`Preparando repositorios`, `Installing packages`/`Instalando paquetes`, `Writing the file system table`/`Escribiendo fstab`, `Configuring the system`/`Configurando el sistema`, `Creating the user`/`Creando el usuario`, `Installing the boot loader`/`Instalando el gestor de arranque`, `Keyboard for graphical sessions`/`Teclado de las sesiones gráficas`, `Preparing Flux for the first boot`/`Preparando Flux para el primer arranque`, `Finishing`/`Terminando`; `inst_title` `"Installing {}"`/`"Instalando {}"`; `inst_title_sim` `"Simulating the install of {}"`/`"Simulando la instalación de {}"`; `inst_output` `"Output"`/`"Salida"`; `key_full_log` `"full log"`/`"log completo"`; `key_scroll` `"scroll"`/`"desplazar"`; `toast_no_interrupt` `"The installation can't be interrupted"`/`"La instalación no se puede interrumpir"`; `fail_title` `"Failed: {}"`/`"Falló: {}"`; `fail_disks` `"The disks may be partly written. Retry starts again from step 1."`/`"Los discos pueden haber quedado a medio escribir. Reintentar empieza de nuevo desde el paso 1."`; `fail_log` `"Log: {}"`/`"Log: {}"`; `btn_retry` `"Retry"`/`"Reintentar"`; `btn_view_log` `"View log"`/`"Ver log"`; `done_title` `"Installation complete"`/`"Instalación completa"`; `done_title_sim` `"Simulation complete"`/`"Simulación completa"`; `done_time` `"Total time"`/`"Tiempo total"`; `done_usb` `"When it restarts, remove the installation USB."`/`"Al reiniciar, sacá el USB de instalación."`; `btn_reboot` `"Restart"`/`"Reiniciar"`; `btn_terminal` `"Exit to the terminal"`/`"Salir a la terminal"`; `reboot_confirm` `"Remove the installation USB, then press Enter to restart."`/`"Sacá el USB de instalación y presioná Enter para reiniciar."`

Layout (as `render_progress_screen` in `tui.py`): header (`WORDMARK_S`, title `inst_title`/`inst_title_sim` with the distro label, subtitle `◆ <compositor> · <m:ss> · <pct>%`, sim badge), `progress_bar(ratio)`; body: left rail 34 columns with the 14 steps (`●` success + time right-aligned, spinner frame `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏` in cyan for the running step, `○` dim pending, `✕` danger failed), `│` rule, right pane: `step_of(n, 14) · <title>` bold, `comet_bar`, blank, `inst_output` in violet, then the log tail filling the rest (dim, each line `fit`); footer rule and `key_bar([("l", key_full_log)], right = log path in dim, or the sim badge)`. `l` switches the body to the full-width log (↑↓ scroll, `l` back). `Failed`: the pane shows `fail_title` in danger, the error wrapped, `fail_disks` and `fail_log` in dim, the last log lines, and buttons `[Reintentar] [Ver log] [Salir]` (←→, Enter; Ver log = `l`). `Done`: a rounded success-coloured card (`done_title`/`done_title_sim`; rows `done_time`, distro, disk model, compositor), `done_usb` in dim, buttons `[Reiniciar] [Salir a la terminal]`; Reiniciar opens the `reboot_confirm` modal (Enter → `Outcome::Reboot`, Esc closes it).

- [ ] **Step 1: Write the failing tests** (Spanish, Simulation, `App::new(fixture_inventory(), …, Some(fixture_plan()), None)` then `begin_install(Some("/var/log/flux-iso/install-1.log"))`; times fed through `Progress` and `tick`):
  - After `Started(Preflight)`, `Line("Preflight checks passed.")`, `Finished(Preflight, 2s)`, `Started(Partition)`, `Line("$ wipefs --all --force /dev/…")`, `tick(42s)`: snapshots at 100×30 and 80×24 show `●` + `0:02` on step 1, the spinner on `Particionando los discos`, `○` on the rest, `Paso 2 de 14`, the two log lines, `0:42` in the header and the sim badge.
  - `press("l")` → full-log snapshot; `press("l")` → back.
  - Ctrl+C while `Installing` → `Outcome::Continue`, toast `La instalación no se puede interrumpir`, screen unchanged.
  - Render at 60×20 → `too_small`; `on_progress(Finished(Partition, 5s))` meanwhile; render at 100×30 → step 2 shows `●` `0:05`.
  - `on_progress(Failed(Failure { step: Packages, error: "pacstrap exited with code 1".into() }))` → `Screen::Failed`; snapshot shows `✕` on `Instalando paquetes`, `Falló: Instalando paquetes`, the error, `Log: /var/log/flux-iso/install-1.log`, the three buttons; `enter` → `Outcome::Retry`; `right enter` → full log; `right right enter` → `Outcome::Quit`; Ctrl+C → `Outcome::Quit`.
  - `on_progress(Done(750s))` → `Screen::Done`; snapshot shows `Simulación completa`, `12:30`, `CachyOS`, the NVMe model, `Hyprland`, `Al reiniciar, sacá el USB de instalación.`; `enter` → modal with `reboot_confirm`; `esc` → closes; `enter enter` → `Outcome::Reboot`; `right enter` → `Outcome::Quit`.
  - `mmss`: 2 s → `0:02`, 750 s → `12:30`, 3723 s → `1:02:03`; `ratio` after Preflight..Repositories done == `7.0 / 19.0`.
- [ ] **Step 2: Run** `cargo test --test install_screens` — Expected: FAIL.
- [ ] **Step 3: Implement** the screens, the `App` changes (Ctrl+C special-cased for `Installing`) and `comet_bar`.
- [ ] **Step 4: Run** `cargo test --test install_screens`, review the snapshots by eye against `tui.py`'s progress and complete screens — Expected: PASS.
- [ ] **Step 5: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 6: Commit** `feat(ui): install progress, error and final screens`.

### Task 9: Wire the engine into `run.rs`

**Files:**
- Modify: `src/run.rs`, `src/ui/screens/summary.rs`, `src/i18n.rs`
- Test: unit tests in `run.rs`; `tests/wizard_summary.rs` (new cases); `tests/install_flow.rs`

**Interfaces:**
- Consumes: everything above; `probe::collect`, `validate_plan`, `mode::current_euid`, `SystemRunner`.
- Produces:
  - `EXIT_INSTALL_FAILED: u8 = 4` (replaces `EXIT_NO_ENGINE`)
  - `run::log_dir(mode: Mode, env: &dyn Fn(&str) -> Option<String>) -> PathBuf` — Real: `/var/log/flux-iso`; Simulation: `$XDG_STATE_HOME/flux-iso`, else `$HOME/.local/state/flux-iso`, else `std::env::temp_dir().join("flux-iso")`; the file is `install-<unix seconds>.log`
  - `run::prepare_install(opts: &Options, mode: Mode, fresh: &Inventory, plan: &Plan, secrets: &SecretsInput, facts: Facts) -> Result<(Ctx, Secrets), Vec<Problem>>` — `validate_plan(plan, fresh, &mode)` + `validate_secrets`; `flux_dir`/`firstboot_dir` made absolute with `std::path::absolute`
  - `summary::ready` also requires `mode != Real || app.allow_real_install`; when it blocks, a warn line `need_experimental` above the buttons
  - i18n (en / es): `need_experimental` `"Real installs need --experimental-install (not tested on real hardware yet)"`/`"La instalación real necesita --experimental-install (todavía no se probó en hardware real)"`; `toast_machine_changed` `"The machine changed: check the summary"`/`"La máquina cambió: revisá el resumen"`; `toast_log_failed` `"Cannot create the log: {}"`/`"No se puede crear el log: {}"`; `sim_reboot` `"Simulation: the computer would restart now."`/`"Simulación: ahora se reiniciaría la computadora."`; `engine_stopped` `"the install engine stopped unexpectedly"`/`"el instalador se detuvo de forma inesperada"`

Flow in `event_loop` / `run`: `build_app` sets `app.allow_real_install = opts.experimental_install`. On `Outcome::Install(plan, secrets)` or `Outcome::Retry` (plan and `SecretsInput` kept from the last Install): re-probe (`probe::collect(&opts.root, &opts.flux_dir, &SystemRunner)`), `prepare_install`; problems → `app.inv = fresh`, `app.go(StepId::Summary)`, toast `toast_machine_changed`; `Log::create(log_dir(..).join(..))` error → toast `toast_log_failed`, stay; exec = `RealExec` in `Mode::Real` (only reachable with `--experimental-install`), else `SimExec::new(&opts.root).with_delay(60 ms)`; `Facts { root: euid == 0, live_iso: /run/archiso exists, uefi: inv.uefi, online: SystemRunner.online(), path: $PATH }`; `engine::spawn`, `app.begin_install(log.path())`. Every loop turn drains the receiver into `app.on_progress` and calls `app.tick(started.elapsed())`; a disconnected receiver before `Failed`/`Done` becomes `Progress::Failed(Failure { step: current or Preflight, error: engine_stopped })`. `Outcome::Reboot` → restore the terminal; Real: `RealExec.run(Cmd::new("systemctl", &["reboot"]), &Log::memory())`; Simulation: print `sim_reboot`; exit 0. `Outcome::Quit` → exit 4 when `app.screen == Screen::Failed`, else 0.

- [ ] **Step 1: Write the failing tests:**
  - `log_dir`: Real → `/var/log/flux-iso`; Simulation with `XDG_STATE_HOME=/s` → `/s/flux-iso`; with only `HOME=/h` → `/h/.local/state/flux-iso`.
  - `prepare_install` in `Mode::Real` with a fresh inventory where the NVMe became `InUse(Mounted("/"))` → `Err` containing `DiskInUse`; in Simulation → `Ok`, and `ctx.flux_dir` is absolute for `--flux-dir ../flux`.
  - `tests/wizard_summary.rs`: `Mode::Real`, full plan and secrets, `allow_real_install == false` → Install disabled and the `need_experimental` text visible at 100×30; `true` → Install enabled.
  - `tests/install_flow.rs`: `engine::spawn` with `SimExec` over `tests/fixtures/root` and the `fixture_plan()` context; draining every event into an `App` (after `begin_install`) ends on `Screen::Done` with all 14 steps `Done`; with `SimExec::fail_on("pacstrap")` it ends on `Screen::Failed` with `failure.step == Packages`.
- [ ] **Step 2: Run** `cargo test` — Expected: FAIL.
- [ ] **Step 3: Implement** the flow above in `run.rs` and the summary gate.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Try it by hand** in a real terminal: `cargo run -- --dry-run --flux-dir ../flux`, walk to the confirmation, type `BORRAR`, watch the 14 steps run in simulation, press `l` twice, shrink below 80×24 and back, press Ctrl+C (toast only), reach the final screen, choose Reiniciar → modal → Enter: the terminal comes back clean and prints the simulation line. Open the log under `~/.local/state/flux-iso/` and check no password appears.
- [ ] **Step 6: Commit** `feat: run the install engine from the wizard`.

### Task 10: Deferred wizard fixes

**Files:**
- Modify: `src/ui/screens/storage.rs`, `src/i18n.rs` (shorter `enc_warn` if needed), `src/cli.rs`, `src/probe/disks.rs`
- Test: `tests/wizard_disks.rs` (new case + updated storage snapshot), unit tests in `cli.rs` and `disks.rs`

**Interfaces:**
- Consumes: existing `storage::draw`, `cli::parse`, `disks::{stable_id, parse}`.

- [ ] **Step 1: Write the failing tests:**
  - Storage at 80×24 (Spanish), encryption on, passphrase `abc` and repeat `abd` (both notes shown): the render contains `no hay recuperación` (from `enc_warn`) **and** the GRUB toggle; same at 100×30.
  - `parse(["--plan", "--dry-run"])` → `Err` naming `--plan` (a value starting with `--` is a missing value, for every option that takes one); `parse(["--plan", "p.json", "--dry-run"])` still works.
  - `stable_id`: `/dev/disk/by-id/usb-SanDisk_Cruzer-part-0:0` → accepted (not a partition link); `ata-X-part12` → rejected; `ata-X-part` (no digits) → accepted.
  - `disks::parse` in-use branches: a partition with `mountpoints: ["[SWAP]"]` → `InUse(Swap)`; children of type `lvm`, `raid1`, `dm` → `InUse(OpenVolume("lvm"))`, `InUse(OpenVolume("raid1"))`, `InUse(OpenVolume("dm"))`; a partition mounted at `/run/archiso/bootmnt` without `iso9660` → `InUse(InstallMedium)`.
- [ ] **Step 2: Run** `cargo test` — Expected: the new storage, cli and `-part` tests FAIL (the in-use tests may already pass: they pin existing behaviour).
- [ ] **Step 3: Implement**: the reminder is always drawn (drop the "gives way" condition; shorten `enc_warn` to one line at the 42-column content width of 80×24 — en `"Asked at every boot; if lost, it cannot be recovered."`, es `"Se pide en cada arranque; si la perdés, no hay recuperación."` — and remove the blank row before the bootloader section when space is short); `cli` rejects `--`-prefixed values; `stable_id` uses a `-part<digits>` suffix match.
- [ ] **Step 4: Run** `cargo test`, accept the storage snapshot change with `cargo insta review` after checking it by eye; then `cargo clippy --all-targets -- -D warnings && cargo fmt --check` — Expected: PASS.
- [ ] **Step 5: Commit** `fix: LUKS reminder at 80x24, option values and partition links`.
