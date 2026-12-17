mod common;

use flux_iso::engine::exec::{Cmd, Exec, ExecError, ExecMode, FileBody, Record, SimExec};
use flux_iso::engine::log::Log;
use flux_iso::engine::{Ctx, Facts, Progress, Secrets, Step, run, simulate};
use flux_iso::plan::{Bootloader, Compositor, DiskId, Distro, Filesystem, Plan, SecretsInput};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::channel;

/// The fixture root (holds `etc/pacman.conf`); the simulation only reads from it.
struct FixtureRoot;

impl FixtureRoot {
    fn path(&self) -> &Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/root"))
    }
}

const SYS: &str = "/dev/disk/by-id/nvme-SYS";
const HOME: &str = "/dev/disk/by-id/ata-HOME";

fn plan() -> Plan {
    Plan {
        version: 1,
        distro: Distro::Cachyos,
        locale: "en_US.UTF-8".into(),
        keymap: "us".into(),
        timezone: "UTC".into(),
        system_disk: DiskId(SYS.into()),
        home_disk: Some(DiskId(HOME.into())),
        root_size_gib: None,
        filesystem: Filesystem::Btrfs,
        encrypt: true,
        bootloader: Bootloader::SystemdBoot,
        hostname: "flux".into(),
        username: "rao".into(),
        compositor: Compositor::Hyprland,
        optional_pkgs: vec![],
    }
}

fn facts(ok: bool) -> Facts {
    Facts { root: ok, live_iso: ok, uefi: ok, online: ok, path: String::new() }
}

fn ctx(plan: Plan, ok: bool) -> Ctx {
    Ctx::new(plan, &common::fixture_inventory(), "/flux".into(), "/firstboot".into(), facts(ok))
}

fn secrets(plan: &Plan) -> Secrets {
    let input = SecretsInput {
        password: "hunter2-secret".into(),
        password_again: "hunter2-secret".into(),
        passphrase: "luks-passphrase-1".into(),
        passphrase_again: "luks-passphrase-1".into(),
    };
    Secrets::from_input(plan, &input)
}

fn in_order(transcript: &str, wanted: &[String]) {
    let mut from = 0;
    for w in wanted {
        let at =
            transcript[from..].find(w.as_str()).unwrap_or_else(|| panic!("missing or out of order: {w}\n{transcript}"));
        from += at + w.len();
    }
}

/// `Exec` that reports real mode but only records (never touches the system).
struct FakeReal(SimExec);

impl Exec for FakeReal {
    fn mode(&self) -> ExecMode {
        ExecMode::Real
    }
    fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError> {
        self.0.run(cmd, log)
    }
    fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError> {
        self.0.output(cmd, log)
    }
    fn write_file(&mut self, p: &Path, m: u32, b: &FileBody, log: &Log) -> Result<(), ExecError> {
        self.0.write_file(p, m, b, log)
    }
    fn read(&self, p: &Path) -> Option<String> {
        self.0.read(p)
    }
    fn exists(&self, p: &Path) -> bool {
        self.0.exists(p)
    }
}

#[test]
fn encrypted_btrfs_with_home_disk_runs_in_order() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = FixtureRoot;
    let (res, t) = simulate(&c, &s, dir.path(), HashMap::new());
    assert!(res.is_ok(), "{res:?}");
    let sgdisk_sys = format!(
        "$ sgdisk --new=1:0:+1024M --typecode=1:ef00 --change-name=1:EFI --new=2:0:0 --typecode=2:8309 --change-name=2:root {SYS}"
    );
    let wanted: Vec<String> = [
        format!("? lsblk -nro PARTUUID {SYS}"),
        format!("$ wipefs --all --force {SYS}"),
        format!("$ sgdisk --zap-all {SYS}"),
        sgdisk_sys,
        format!("$ partprobe {SYS}"),
        "$ udevadm settle".into(),
        format!("? lsblk -nro PARTUUID {HOME}"),
        format!("$ wipefs --all --force {HOME}"),
        format!("$ sgdisk --zap-all {HOME}"),
        format!("$ sgdisk --new=1:0:0 --typecode=1:8309 --change-name=1:home {HOME}"),
        format!("$ partprobe {HOME}"),
        "$ udevadm settle".into(),
        format!("$ cryptsetup luksFormat --type luks2 --batch-mode --key-file=- {SYS}-part2 < <oculta>"),
        format!("$ cryptsetup open --key-file=- {SYS}-part2 flux-root < <oculta>"),
        format!("$ cryptsetup luksFormat --type luks2 --batch-mode --key-file=- {HOME}-part1 < <oculta>"),
        format!("$ cryptsetup open --key-file=- {HOME}-part1 flux-home < <oculta>"),
        format!("$ mkfs.fat -F 32 -n EFI {SYS}-part1"),
        "$ mkfs.btrfs -f -L root /dev/mapper/flux-root".into(),
        "$ mkfs.btrfs -f -L home /dev/mapper/flux-home".into(),
        "$ mount /dev/mapper/flux-root /mnt".into(),
        "$ btrfs subvolume create /mnt/@\n".into(),
        "$ btrfs subvolume create /mnt/@log".into(),
        "$ btrfs subvolume create /mnt/@pkg".into(),
        "$ btrfs subvolume create /mnt/@snapshots".into(),
        "$ umount /mnt\n".into(),
        "$ mount --mkdir -o subvol=@,noatime,compress=zstd /dev/mapper/flux-root /mnt\n".into(),
        format!("$ mount --mkdir -o fmask=0077,dmask=0077 {SYS}-part1 /mnt/boot"),
        "$ mount --mkdir -o noatime,compress=zstd /dev/mapper/flux-home /mnt/home".into(),
        "$ install -D -m 0600 /var/log/flux-iso/install.log /mnt/var/log/flux-iso/install.log".into(),
        "$ umount -R /mnt".into(),
        "$ cryptsetup close flux-home".into(),
        "$ cryptsetup close flux-root".into(),
    ]
    .to_vec();
    in_order(&t, &wanted);
    assert!(!t.contains("@home"));
    assert!(!t.contains("hunter2-secret") && !t.contains("luks-passphrase-1"));
    assert!(t.contains("timedatectl set-ntp true"));
}

#[test]
fn unencrypted_ext4_with_sized_root() {
    let mut p = plan();
    p.encrypt = false;
    p.home_disk = None;
    p.filesystem = Filesystem::Ext4;
    p.root_size_gib = Some(100);
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = FixtureRoot;
    let (res, t) = simulate(&c, &s, dir.path(), HashMap::new());
    assert!(res.is_ok());
    assert!(t.contains("--new=2:0:+100G --typecode=2:8300"));
    assert!(t.contains(&format!("$ mkfs.ext4 -F -L root {SYS}-part2")));
    assert!(t.contains(&format!("$ mount {SYS}-part2 /mnt\n")));
    assert!(!t.contains("cryptsetup open") && !t.contains("luksFormat") && !t.contains("btrfs"));
}

#[test]
fn partuuids_are_remembered_lowercase() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = FixtureRoot;
    let mut exec = SimExec::new(dir.path())
        .with_outputs(HashMap::from([(format!("lsblk -nro PARTUUID {SYS}"), "\nABCD-01\nEF-02\n".to_string())]));
    let log = Log::memory();
    let mut job =
        flux_iso::engine::job::Job { ctx: &c, secrets: &s, exec: &mut exec, log: &log, erased_partuuids: vec![] };
    flux_iso::engine::steps::storage::partition(&mut job).unwrap();
    assert_eq!(job.erased_partuuids, vec!["abcd-01", "ef-02"]);
}

#[test]
fn a_failing_step_cleans_up_and_reports() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = FixtureRoot;
    let mut exec = SimExec::new(dir.path()).fail_on("mkfs.btrfs");
    let log = Log::memory();
    let (tx, rx) = channel();
    let err = run(&c, &s, &mut exec, &log, Some(&tx)).unwrap_err();
    assert_eq!(err.step, Step::Format);
    assert!(err.error.contains("mkfs.btrfs"));
    let recs: Vec<String> = exec.records().iter().map(Record::render).collect();
    assert!(!recs.iter().any(|r| r.starts_with("$ mount")));
    let tail: Vec<&str> = recs[recs.len() - 3..].iter().map(String::as_str).collect();
    assert_eq!(tail, ["$ umount -R /mnt", "$ cryptsetup close flux-home", "$ cryptsetup close flux-root"]);
    drop(tx);
    let events: Vec<Progress> = rx.iter().collect();
    assert_eq!(events.first(), Some(&Progress::Started(Step::Preflight)));
    assert!(matches!(events.last(), Some(Progress::Failed(f)) if f.step == Step::Format));
    assert!(!events.iter().any(|e| matches!(e, Progress::Done(_))));
    assert!(log.text().contains("Step format failed:"));
}

#[test]
fn preflight_in_simulation_continues_despite_problems() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), false), secrets(&p));
    let dir = FixtureRoot;
    let mut exec = SimExec::new(dir.path());
    let log = Log::memory();
    run(&c, &s, &mut exec, &log, None).unwrap();
    assert!(log.text().contains("Simulation: continuing despite the problems above."));
    assert!(exec.transcript().contains("$ timedatectl set-ntp true"));
}

#[test]
fn preflight_fails_in_real_mode_with_problems() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), false), secrets(&p));
    let dir = FixtureRoot;
    let mut exec = FakeReal(SimExec::new(dir.path()));
    let log = Log::memory();
    let err = run(&c, &s, &mut exec, &log, None).unwrap_err();
    assert_eq!(err.step, Step::Preflight);
    assert!(err.error.contains("not running as root; "));
    assert!(!exec.0.transcript().contains("sgdisk"));
}

#[test]
fn secrets_never_render() {
    let p = plan();
    let s = secrets(&p);
    let d = format!("{s:?}");
    assert!(!d.contains("hunter2-secret") && !d.contains("luks-passphrase-1"));
    let mut q = p.clone();
    q.encrypt = false;
    assert!(secrets(&q).passphrase.is_none());
}

#[test]
fn spawn_streams_progress_and_lines() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = FixtureRoot;
    let rx = flux_iso::engine::spawn(c, s, Box::new(SimExec::new(dir.path())), Log::memory());
    let events: Vec<Progress> = rx.iter().collect();
    assert!(events.contains(&Progress::Started(Step::Preflight)));
    assert!(events.iter().any(|e| matches!(e, Progress::Line(l) if l.starts_with("== [1/14] preflight"))));
    assert!(matches!(events.last(), Some(Progress::Done(_))));
}

#[test]
fn cachyos_repositories_packages_and_fstab() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let (res, t) = simulate(&c, &s, FixtureRoot.path(), HashMap::new());
    assert!(res.is_ok(), "{res:?}");
    let wanted: Vec<String> = [
        "$ pacman-key --recv-keys F3B607488DB35A47 --keyserver keyserver.ubuntu.com",
        "$ pacman-key --lsign-key F3B607488DB35A47",
        "> /etc/pacman.conf (0644)",
        "Server = https://mirror.cachyos.org/repo/$arch/$repo",
        "$ pacman -Sy --noconfirm --needed cachyos-keyring cachyos-mirrorlist cachyos-v3-mirrorlist cachyos-v4-mirrorlist",
        "> /etc/pacman.conf (0644)",
        "Architecture = x86_64 x86_64_v3",
        "[cachyos-v3]",
        "$ pacman -Sy\n",
        "$ pacstrap /mnt base linux-cachyos",
        "> /mnt/etc/pacman.conf (0644)",
        "[cachyos-v3]",
        "$ arch-chroot /mnt pacman-key --populate archlinux cachyos",
        "$ arch-chroot /mnt chwd -a",
        "? genfstab -U /mnt",
        "> /mnt/etc/fstab (0644)",
    ]
    .map(String::from)
    .to_vec();
    in_order(&t, &wanted);
    assert!(!t.contains("pacstrap -K"));
}

#[test]
fn arch_has_no_repositories_and_uses_keyring_flag() {
    let mut p = plan();
    p.distro = Distro::Arch;
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let (res, t) = simulate(&c, &s, FixtureRoot.path(), HashMap::new());
    assert!(res.is_ok(), "{res:?}");
    assert!(t.contains("$ pacstrap -K /mnt base linux linux-firmware"));
    assert!(!t.contains("pacman-key") && !t.contains("chwd"));
}

#[test]
fn cachyos_without_pacman_conf_fails_at_repositories() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let dir = tempfile::tempdir().unwrap();
    let mut exec = SimExec::new(dir.path());
    let err = run(&c, &s, &mut exec, &Log::memory(), None).unwrap_err();
    assert_eq!(err.step, Step::Repositories);
}

#[test]
fn real_mode_empty_genfstab_fails() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let mut exec = FakeReal(
        SimExec::new(FixtureRoot.path()).with_outputs(HashMap::from([("genfstab -U /mnt".into(), "  \n".into())])),
    );
    let log = Log::memory();
    let mut job =
        flux_iso::engine::job::Job { ctx: &c, secrets: &s, exec: &mut exec, log: &log, erased_partuuids: vec![] };
    let err = flux_iso::engine::steps::base::fstab(&mut job).unwrap_err();
    assert!(err.0.contains("genfstab produced nothing"));
    assert!(!exec.0.transcript().contains("> /mnt/etc/fstab"));
}
