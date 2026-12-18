mod common;

use flux_iso::engine::exec::{Cmd, Exec, ExecError, ExecMode, FileBody, Record, SimExec};
use flux_iso::engine::log::Log;
use flux_iso::engine::{Ctx, Facts, Progress, Secrets, Step, run, simulate};
use flux_iso::plan::{Bootloader, DiskId, Distro, Filesystem, Plan, SecretsInput};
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
        home_size_gib: None,
        filesystem: Filesystem::Btrfs,
        encrypt: true,
        bootloader: Bootloader::SystemdBoot,
        hostname: "flux".into(),
        username: "rao".into(),
    }
}

fn facts(ok: bool) -> Facts {
    Facts { root: ok, live_iso: ok, uefi: ok, online: ok, path: String::new() }
}

/// The fixture inventory, made to know the plan's disks, locale, keymap and time zone.
fn inventory_for(plan: &Plan) -> flux_iso::probe::Inventory {
    let mut inv = common::fixture_inventory();
    let template = inv.disks[0].clone();
    let mut ids = vec![plan.system_disk.clone()];
    ids.extend(plan.home_disk.clone());
    inv.disks = ids.into_iter().map(|id| flux_iso::probe::disks::Disk { id, ..template.clone() }).collect();
    inv.locales.push(plan.locale.clone());
    inv.keymaps.push(plan.keymap.clone());
    inv.timezones.push(plan.timezone.clone());
    inv
}

fn ctx(plan: Plan, ok: bool) -> Ctx {
    let inv = inventory_for(&plan);
    Ctx::new(plan, &inv, "/flux".into(), "/firstboot".into(), facts(ok))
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
    fn resolve(&self, p: &Path) -> Option<std::path::PathBuf> {
        self.0.resolve(p)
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
fn sized_home_leaves_the_rest_of_its_disk_free() {
    let mut p = plan();
    p.home_size_gib = Some(500);
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let (res, t) = simulate(&c, &s, FixtureRoot.path(), HashMap::new());
    assert!(res.is_ok(), "{res:?}");
    assert!(t.contains(&format!("$ sgdisk --new=1:0:+500G --typecode=1:8309 --change-name=1:home {HOME}")), "{t}");
    // The system disk keeps its own size.
    assert!(t.contains("--new=2:0:0 --typecode=2:8309 --change-name=2:root"));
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
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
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
    // Nothing was mounted yet, so only the volumes this run opened are closed.
    let tail: Vec<&str> = recs[recs.len() - 2..].iter().map(String::as_str).collect();
    assert_eq!(tail, ["$ cryptsetup close flux-home", "$ cryptsetup close flux-root"]);
    assert!(!recs.iter().any(|r| r.starts_with("$ umount")));
    drop(tx);
    let events: Vec<Progress> = rx.iter().collect();
    assert_eq!(events.first(), Some(&Progress::Started(Step::Preflight)));
    assert!(matches!(events.last(), Some(Progress::Failed(f)) if f.step == Step::Format));
    assert!(!events.iter().any(|e| matches!(e, Progress::Done(_))));
    assert!(log.text().contains("Step format failed:"));
}

#[test]
fn a_finished_install_stays_mounted_until_it_is_released() {
    let p = plan();
    let (c, s) = (ctx(p.clone(), true), secrets(&p));
    let mut exec = SimExec::new(FixtureRoot.path());
    let log = Log::memory();
    run(&c, &s, &mut exec, &log, None).unwrap();
    let t = exec.transcript();
    assert!(!t.contains("umount -R") && !t.contains("cryptsetup close"), "{t}");
    flux_iso::engine::release(&p, &mut exec, &log).unwrap();
    let t = exec.transcript();
    assert!(t.ends_with("$ umount -R /mnt\n$ cryptsetup close flux-home\n$ cryptsetup close flux-root"), "{t}");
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
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
    let err = flux_iso::engine::steps::base::fstab(&mut job).unwrap_err();
    assert!(err.0.contains("genfstab produced nothing"));
    assert!(!exec.0.transcript().contains("> /mnt/etc/fstab"));
}

fn arch_ext4(boot: Bootloader) -> Plan {
    let mut p = plan();
    p.distro = Distro::Arch;
    p.filesystem = Filesystem::Ext4;
    p.encrypt = false;
    p.home_disk = None;
    p.bootloader = boot;
    p.locale = "es_AR.UTF-8".into();
    p.keymap = "la-latin1".into();
    p.timezone = "America/Argentina/Buenos_Aires".into();
    p.hostname = "flux-pc".into();
    p.username = "adrao".into();
    p
}

fn sim(p: &Plan, nvidia: Option<flux_iso::probe::gpu::NvidiaSetup>) -> String {
    let mut c = ctx(p.clone(), true);
    if let Some(n) = nvidia {
        c.nvidia = n;
    }
    let (res, t) = simulate(&c, &secrets(p), FixtureRoot.path(), HashMap::new());
    assert!(res.is_ok(), "{res:?}");
    assert!(!t.contains("hunter2-secret") && !t.contains("luks-passphrase-1"));
    t
}

#[test]
fn arch_ext4_systemd_boot_system_users_boot_keyboard() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let t = sim(&p, Some(flux_iso::probe::gpu::NvidiaSetup::None));
    let wanted: Vec<String> = [
        "$ arch-chroot /mnt ln -sf /usr/share/zoneinfo/America/Argentina/Buenos_Aires /etc/localtime",
        "$ arch-chroot /mnt hwclock --systohc",
        "> /mnt/etc/locale.gen (0644)\n    | es_AR.UTF-8 UTF-8\n    | en_US.UTF-8 UTF-8",
        "$ arch-chroot /mnt locale-gen",
        "> /mnt/etc/locale.conf (0644)\n    | LANG=es_AR.UTF-8",
        "> /mnt/etc/vconsole.conf (0644)\n    | KEYMAP=la-latin1",
        "> /mnt/etc/hostname (0644)\n    | flux-pc",
        "> /mnt/etc/hosts (0644)\n    | 127.0.0.1 localhost\n    | ::1 localhost\n    | 127.0.1.1 flux-pc.localdomain flux-pc",
        "$ arch-chroot /mnt mkinitcpio -P",
        "$ arch-chroot /mnt systemctl enable NetworkManager.service fstrim.timer",
        "$ arch-chroot /mnt useradd -m -G wheel -s /bin/bash adrao",
        "$ arch-chroot /mnt chpasswd < <oculta>",
        "$ arch-chroot /mnt passwd -l root",
        "> /mnt/etc/sudoers.d/10-wheel.tmp (0440)",
        "$ arch-chroot /mnt visudo -cf /etc/sudoers.d/10-wheel.tmp",
        "> /mnt/etc/sudoers.d/10-wheel (0440)\n    | %wheel ALL=(ALL:ALL) ALL",
        "$ arch-chroot /mnt visudo -cf /etc/sudoers.d/10-wheel\n",
        "? efibootmgr -v",
        "$ arch-chroot /mnt bootctl install --variables=no",
        &format!("$ efibootmgr --create --disk {SYS} --part 1 --label 'Arch Linux' --loader '\\EFI\\systemd\\systemd-bootx64.efi'"),
        "> /mnt/boot/loader/loader.conf (0644)\n    | default arch.conf\n    | timeout 3\n    | console-mode max\n    | editor no",
        "> /mnt/boot/loader/entries/arch.conf (0644)\n    | title   Arch Linux\n    | linux   /vmlinuz-linux\n    | initrd  /initramfs-linux.img",
        &format!("    | options root=UUID=SIMULATED-UUID-{}-part2 rw", SYS.rsplit('/').next().unwrap()),
        "> /mnt/etc/X11/xorg.conf.d/00-keyboard.conf (0644)",
        "Option \"XkbLayout\" \"latam\"",
    ]
    .map(String::from)
    .to_vec();
    in_order(&t, &wanted);
    assert!(!t.contains("flux-iso.conf") && !t.contains("XkbVariant") && !t.contains("cryptsetup"));
    // the staging sudoers is validated before the real file exists
    let stage = t.find("visudo -cf /etc/sudoers.d/10-wheel.tmp").unwrap();
    assert!(stage < t.find("> /mnt/etc/sudoers.d/10-wheel (0440)").unwrap());
}

#[test]
fn failing_sudoers_validation_stops_before_the_real_file() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path()).fail_on("arch-chroot /mnt visudo");
    let err = run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap_err();
    assert_eq!(err.step, Step::Users);
    assert!(!exec.transcript().contains("> /mnt/etc/sudoers.d/10-wheel (0440)"));
    assert!(!exec.transcript().contains("efibootmgr"));
}

#[test]
fn cachyos_btrfs_luks_grub_with_home_disk() {
    let mut p = plan();
    p.bootloader = Bootloader::Grub;
    let t = sim(&p, None);
    let sys = SYS.rsplit('/').next().unwrap();
    let home = HOME.rsplit('/').next().unwrap();
    let wanted: Vec<String> = [
        "> /mnt/etc/mkinitcpio.conf.d/flux-iso.conf (0644)\n    | HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck)",
        "$ arch-chroot /mnt mkinitcpio -P",
        "$ install -d -m 0700 /mnt/etc/cryptsetup-keys.d",
        "$ install -m 0400 /dev/null /mnt/etc/cryptsetup-keys.d/home.key",
        "$ dd if=/dev/urandom of=/mnt/etc/cryptsetup-keys.d/home.key bs=64 count=1 iflag=fullblock conv=notrunc status=none",
        &format!("$ cryptsetup luksAddKey --key-file=- {HOME}-part1 /mnt/etc/cryptsetup-keys.d/home.key < <oculta>"),
        &format!("> /mnt/etc/crypttab (0600)\n    | home UUID=SIMULATED-UUID-{home}-part1 /etc/cryptsetup-keys.d/home.key luks"),
        "$ arch-chroot /mnt systemctl enable",
        "$ arch-chroot /mnt grub-install --target=x86_64-efi --efi-directory=/boot --bootloader-id=GRUB --no-nvram",
        "--label CachyOS --loader '\\EFI\\GRUB\\grubx64.efi'",
        &format!("$ arch-chroot /mnt sed -i -e 's|^GRUB_CMDLINE_LINUX=.*|GRUB_CMDLINE_LINUX=\"rd.luks.name=SIMULATED-UUID-{sys}-part2=flux-root\"|' /etc/default/grub"),
        "$ arch-chroot /mnt grub-mkconfig -o /boot/grub/grub.cfg",
    ]
    .map(String::from)
    .to_vec();
    in_order(&t, &wanted);
    assert!(!t.contains("loader/entries") && !t.contains("modeset"));
}

#[test]
fn arch_open_nvidia_adds_modeset_and_early_modules() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let t = sim(&p, Some(flux_iso::probe::gpu::NvidiaSetup::ArchOpen));
    let wanted: Vec<String> = [
        "| MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)",
        "$ arch-chroot /mnt mkinitcpio -P",
        "-part2 rw nvidia_drm.modeset=1",
    ]
    .map(String::from)
    .to_vec();
    in_order(&t, &wanted);
    // CachyOS leaves the driver to chwd.
    let mut c = plan();
    c.home_disk = None;
    c.encrypt = false;
    let t = sim(&c, Some(flux_iso::probe::gpu::NvidiaSetup::CachyosChwd));
    assert!(!t.contains("modeset") && t.contains("| default cachyos.conf"));
    assert!(t.contains("> /mnt/boot/loader/entries/cachyos.conf (0644)"));
}

#[test]
fn stale_firmware_entries_are_removed_before_the_new_one() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path()).with_outputs(HashMap::from([
        (format!("lsblk -nro PARTUUID {SYS}"), "0A1B-02\n".to_string()),
        (
            "efibootmgr -v".to_string(),
            "BootOrder: 0001\nBoot0001* Arch Linux\tHD(1,GPT,0a1b-02,0x800)\nBoot0003* Windows\tHD(1,GPT,ffee,0x800)\n"
                .to_string(),
        ),
    ]));
    run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap();
    let t = exec.transcript();
    in_order(&t, &["$ efibootmgr --bootnum 0001 --delete-bootnum".into(), "$ efibootmgr --create".into()]);
    assert!(!t.contains("--bootnum 0003"));
}

#[test]
fn a_failed_delete_of_an_old_entry_is_only_logged() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path()).fail_on("efibootmgr --bootnum").with_outputs(HashMap::from([
        (format!("lsblk -nro PARTUUID {SYS}"), "0a1b\n".to_string()),
        ("efibootmgr -v".to_string(), "Boot0001* X\tHD(1,GPT,0a1b)\n".to_string()),
    ]));
    let log = Log::memory();
    run(&c, &secrets(&p), &mut exec, &log, None).unwrap();
    assert!(log.text().contains("could not remove the old boot entry 0001"));
    assert!(exec.transcript().contains("$ efibootmgr --create"));
}

#[test]
fn unknown_keymap_writes_nothing_and_warns() {
    let mut p = arch_ext4(Bootloader::SystemdBoot);
    p.keymap = "nonexistent".into();
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path());
    let log = Log::memory();
    run(&c, &secrets(&p), &mut exec, &log, None).unwrap();
    assert!(!exec.transcript().contains("00-keyboard.conf"));
    assert!(log.text().contains("no graphical keyboard layout known for nonexistent"));
}

#[test]
fn password_reaches_chpasswd_only_through_stdin() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path());
    let log = Log::memory();
    run(&c, &secrets(&p), &mut exec, &log, None).unwrap();
    assert!(!exec.transcript().contains("hunter2") && !log.text().contains("hunter2"));
    let at = exec.records().iter().position(|r| r.render().contains("chpasswd")).unwrap();
    assert_eq!(exec.records()[at].render(), "$ arch-chroot /mnt chpasswd < <oculta>");
}

const FB: &str = "/usr/share/flux-iso/firstboot";
const IW_DEV: &str = include_str!("fixtures/iw-dev.txt");

fn flux_plan() -> Plan {
    arch_ext4(Bootloader::SystemdBoot)
}

fn flux_ctx(p: &Plan) -> Ctx {
    let mut c = ctx(p.clone(), true);
    c.flux_dir = "/usr/share/flux-iso/flux".into();
    c.firstboot_dir = FB.into();
    c
}

fn flux_run(root: &Path, outputs: HashMap<String, String>) -> (String, String) {
    let p = flux_plan();
    let (c, s) = (flux_ctx(&p), secrets(&p));
    let mut exec = SimExec::new(root).with_outputs(outputs);
    let log = Log::memory();
    run(&c, &s, &mut exec, &log, None).unwrap();
    (exec.transcript(), log.text())
}

#[test]
fn flux_step_prepares_first_boot_and_wifi() {
    let (t, log) = flux_run(FixtureRoot.path(), HashMap::from([("iw dev".into(), IW_DEV.into())]));
    let wanted: Vec<String> = [
        "$ arch-chroot /mnt install -d -o adrao -g adrao -m 0755 /home/adrao/.cache",
        "$ cp -a /usr/share/flux-iso/flux /mnt/home/adrao/.cache/flux-installer",
        "$ arch-chroot /mnt chown -R adrao:adrao /home/adrao/.cache/flux-installer",
        "$ install -D -m 0755 /usr/share/flux-iso/firstboot/flux-firstboot /mnt/usr/local/bin/flux-firstboot",
        "$ install -D -m 0644 /usr/share/flux-iso/firstboot/flux-firstboot.service /mnt/etc/systemd/system/flux-firstboot.service",
        "> /mnt/etc/flux-iso/firstboot.env (0644)",
        "    | FLUX_USER=adrao\n",
        "$ arch-chroot /mnt systemctl enable flux-firstboot.service",
        "> /mnt/etc/NetworkManager/system-connections/HomeNet.nmconnection (0600)",
        "psk=<oculta>",
    ]
    .map(String::from)
    .to_vec();
    in_order(&t, &wanted);
    // Flux's own installer asks for the compositor and the apps on first boot.
    assert!(!t.contains("FLUX_COMPOSITORS") && !t.contains("FLUX_OPTIONAL_PKGS"));
    assert!(!t.contains("correct horse battery") && !log.contains("correct horse battery"));
    assert!(!log.contains("does not exist"));
}

#[test]
fn flux_step_in_an_empty_root_logs_the_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let (t, log) = flux_run(dir.path(), HashMap::new());
    assert!(t.contains("$ cp -a /usr/share/flux-iso/flux /mnt/home/adrao/.cache/flux-installer"));
    assert!(t.contains("$ arch-chroot /mnt systemctl enable flux-firstboot.service"));
    for p in ["/usr/share/flux-iso/flux ", FB] {
        assert!(log.contains(&format!("warning: {p}")), "{p}\n{log}");
    }
    assert!(log.contains("no Wi-Fi network to copy"));
    assert!(!t.contains(".nmconnection"));
}

#[test]
fn flux_step_without_a_saved_key_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (t, log) = flux_run(dir.path(), HashMap::from([("iw dev".into(), IW_DEV.into())]));
    assert!(!t.contains(".nmconnection"));
    assert!(log.contains("no saved Wi-Fi key for HomeNet"));
}

#[test]
fn flux_step_real_mode_needs_the_flux_dir() {
    let dir = tempfile::tempdir().unwrap();
    let p = flux_plan();
    let (c, s) = (flux_ctx(&p), secrets(&p));
    let mut exec = FakeReal(SimExec::new(dir.path()));
    let log = Log::memory();
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
    let err = flux_iso::engine::steps::flux::flux(&mut job).unwrap_err();
    assert!(err.0.contains("/usr/share/flux-iso/flux"), "{}", err.0);
    assert!(!exec.0.transcript().contains("cp -a"));
}

#[test]
fn flux_step_finds_the_iwd_file_of_an_ssid_with_a_space() {
    let iw = "phy#0\n\tInterface wlan0\n\t\tssid Home Wifi\n";
    let (t, log) = flux_run(FixtureRoot.path(), HashMap::from([("iw dev".into(), iw.into())]));
    assert!(t.contains("> /mnt/etc/NetworkManager/system-connections/Home Wifi.nmconnection (0600)"), "{t}");
    assert!(t.contains("    | psk=<oculta>"));
    assert!(!t.contains("spaced pass phrase") && !log.contains("spaced pass phrase"));
}

#[test]
fn an_invalid_plan_stops_at_preflight_before_touching_disks() {
    for edit in [(|p: &mut Plan| p.username = "Bad User".into()) as fn(&mut Plan), |p: &mut Plan| {
        p.hostname = "Bad_Host".into()
    }] {
        let mut p = plan();
        edit(&mut p);
        let (c, s) = (ctx(p.clone(), true), secrets(&p));
        let (res, t) = simulate(&c, &s, FixtureRoot.path(), HashMap::new());
        let err = res.unwrap_err();
        assert_eq!(err.step, Step::Preflight);
        assert!(err.error.contains("not valid"), "{}", err.error);
        assert!(!t.contains("wipefs") && !t.contains("sgdisk"), "{t}");
    }
}

// ---- Final-review fixes (I1–I6 and two deferred minors) ----

/// Records like `SimExec` (reads and links come from its root) and reports Real or Simulation mode. A command whose
/// display is exactly a key of `fail` fails that many times (`usize::MAX`: always), then succeeds.
struct Scripted {
    sim: SimExec,
    real: bool,
    fail: HashMap<String, usize>,
}

impl Scripted {
    fn new(root: &Path, real: bool) -> Scripted {
        Scripted { sim: SimExec::new(root), real, fail: HashMap::new() }
    }
    fn outputs(mut self, outputs: &[(&str, &str)]) -> Scripted {
        let map = outputs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        self.sim = self.sim.with_outputs(map);
        self
    }
    fn failing(mut self, cmd: &str, times: usize) -> Scripted {
        self.fail.insert(cmd.to_string(), times);
        self
    }
    fn transcript(&self) -> String {
        self.sim.transcript()
    }
}

impl Exec for Scripted {
    fn mode(&self) -> ExecMode {
        if self.real { ExecMode::Real } else { ExecMode::Simulation }
    }
    fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError> {
        self.sim.run(cmd, log)?;
        match self.fail.get_mut(&cmd.display()) {
            Some(n) if *n > 0 => {
                *n = n.saturating_sub(if *n == usize::MAX { 0 } else { 1 });
                Err(ExecError::Failed { cmd: cmd.display(), code: Some(1) })
            }
            _ => Ok(()),
        }
    }
    fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError> {
        let out = self.sim.output(cmd, log)?;
        match self.fail.get_mut(&cmd.display()) {
            Some(n) if *n > 0 => {
                *n = n.saturating_sub(if *n == usize::MAX { 0 } else { 1 });
                Err(ExecError::Failed { cmd: cmd.display(), code: Some(1) })
            }
            _ => Ok(out),
        }
    }
    fn write_file(&mut self, p: &Path, m: u32, b: &FileBody, log: &Log) -> Result<(), ExecError> {
        self.sim.write_file(p, m, b, log)
    }
    fn read(&self, p: &Path) -> Option<String> {
        self.sim.read(p)
    }
    fn exists(&self, p: &Path) -> bool {
        self.sim.exists(p)
    }
    fn resolve(&self, p: &Path) -> Option<std::path::PathBuf> {
        self.sim.resolve(p)
    }
}

const REAL_COMMANDS: [&str; 19] = [
    "wipefs",
    "sgdisk",
    "partprobe",
    "udevadm",
    "mkfs.fat",
    "pacstrap",
    "genfstab",
    "arch-chroot",
    "blkid",
    "mount",
    "umount",
    "efibootmgr",
    "lsblk",
    "mkfs.btrfs",
    "btrfs",
    "mkfs.ext4",
    "cryptsetup",
    "pacman-key",
    "pacman",
];

/// A fake live system where a real-mode preflight passes: every command on `PATH`, the plan's disks linked to
/// `/dev/nvme0n1` and `/dev/sda`, their new partition links present, and nothing at `/mnt`.
fn real_root() -> tempfile::TempDir {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    std::fs::create_dir_all(r.join("bin")).unwrap();
    for c in REAL_COMMANDS {
        let p = r.join("bin").join(c);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::create_dir_all(r.join("dev/disk/by-id")).unwrap();
    std::fs::create_dir_all(r.join("dev/mapper")).unwrap();
    symlink("../../nvme0n1", r.join(SYS.trim_start_matches('/'))).unwrap();
    symlink("../../sda", r.join(HOME.trim_start_matches('/'))).unwrap();
    for p in [format!("{SYS}-part1"), format!("{SYS}-part2"), format!("{HOME}-part1")] {
        std::fs::write(r.join(p.trim_start_matches('/')), "").unwrap();
    }
    std::fs::create_dir_all(r.join("proc")).unwrap();
    std::fs::write(
        r.join("proc/mounts"),
        "proc /proc proc rw 0 0\n/dev/loop0 /run/archiso/airootfs squashfs ro 0 0\n/dev/sdc1 /mnt2 vfat rw 0 0\n",
    )
    .unwrap();
    dir
}

/// The plan's context on the fake live system of `real_root`: system disk `/dev/nvme0n1`, home `/dev/sda`.
fn real_ctx(p: &Plan, root: &Path) -> Ctx {
    let mut inv = inventory_for(p);
    inv.disks[0].dev = "/dev/nvme0n1".into();
    if inv.disks.len() > 1 {
        inv.disks[1].dev = "/dev/sda".into();
    }
    let facts = Facts { path: root.join("bin").display().to_string(), ..facts(true) };
    Ctx::new(p.clone(), &inv, "/flux".into(), "/firstboot".into(), facts)
}

fn grub_plan() -> Plan {
    let mut p = plan();
    p.bootloader = Bootloader::Grub;
    p
}

const SYS_LUKS_LINE: &str = "GRUB_CMDLINE_LINUX=\"rd.luks.name=SIMULATED-UUID-nvme-SYS-part2=flux-root\"";

fn grub_in_real_mode(default_grub: Option<&str>) -> (Result<(), String>, String) {
    let dir = real_root();
    if let Some(text) = default_grub {
        std::fs::create_dir_all(dir.path().join("mnt/etc/default")).unwrap();
        std::fs::write(dir.path().join("mnt/etc/default/grub"), text).unwrap();
    }
    let p = grub_plan();
    let (c, s) = (real_ctx(&p, dir.path()), secrets(&p));
    let mut exec = Scripted::new(dir.path(), true);
    let log = Log::memory();
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
    let res = flux_iso::engine::steps::boot::bootloader(&mut job).map_err(|e| e.0);
    (res, exec.transcript())
}

#[test]
fn i1_grub_cmdline_line_missing_after_sed_is_appended() {
    let (res, t) = grub_in_real_mode(Some("GRUB_DEFAULT=0\nGRUB_TIMEOUT=5"));
    assert!(res.is_ok(), "{res:?}\n{t}");
    let written =
        format!("> /mnt/etc/default/grub (0644)\n    | GRUB_DEFAULT=0\n    | GRUB_TIMEOUT=5\n    | {SYS_LUKS_LINE}");
    in_order(
        &t,
        &[
            "$ arch-chroot /mnt sed -i -e".into(),
            written,
            "$ arch-chroot /mnt grub-mkconfig -o /boot/grub/grub.cfg".into(),
        ],
    );
}

#[test]
fn i1_grub_cmdline_line_present_is_left_alone() {
    let (res, t) = grub_in_real_mode(Some(&format!("GRUB_DEFAULT=0\n{SYS_LUKS_LINE}\n")));
    assert!(res.is_ok(), "{res:?}\n{t}");
    assert!(!t.contains("> /mnt/etc/default/grub"), "{t}");
    assert!(t.contains("grub-mkconfig"));
}

#[test]
fn i1_unreadable_default_grub_fails_before_grub_mkconfig() {
    let (res, t) = grub_in_real_mode(None);
    let err = res.unwrap_err();
    assert!(err.contains("/mnt/etc/default/grub"), "{err}");
    assert!(!t.contains("grub-mkconfig"), "{t}");
}

#[test]
fn i1_bad_character_is_refused_before_grub_install() {
    let p = grub_plan();
    let c = ctx(p.clone(), true);
    let s = secrets(&p);
    let mut exec = Scripted::new(FixtureRoot.path(), false)
        .outputs(&[(&format!("blkid -s UUID -o value {SYS}-part2"), "bad\"uuid\n")]);
    let log = Log::memory();
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
    let err = flux_iso::engine::steps::boot::bootloader(&mut job).unwrap_err();
    assert!(err.0.contains("unexpected character"), "{}", err.0);
    let t = exec.transcript();
    assert!(!t.contains("grub-install") && !t.contains("efibootmgr --create"), "{t}");
}

#[test]
fn i2_grub_also_installs_the_removable_fallback_loader() {
    let t = sim(&grub_plan(), None);
    in_order(
        &t,
        &[
            "$ arch-chroot /mnt grub-install --target=x86_64-efi --efi-directory=/boot --bootloader-id=GRUB --no-nvram\n"
                .into(),
            "$ arch-chroot /mnt grub-install --target=x86_64-efi --efi-directory=/boot --removable\n".into(),
            "$ efibootmgr --create".into(),
        ],
    );
}

fn partition_in_real_mode(exec: Scripted, root: &Path) -> (Result<(), String>, String) {
    let p = plan();
    let (c, s) = (real_ctx(&p, root), secrets(&p));
    let mut exec = exec;
    let log = Log::memory();
    let mut job = flux_iso::engine::job::Job::new(&c, &s, &mut exec, &log);
    let res = flux_iso::engine::steps::storage::partition(&mut job).map_err(|e| e.0);
    (res, exec.transcript())
}

fn lsblk_types(sys: &'static str, home: &'static str) -> [(String, &'static str); 2] {
    [(format!("lsblk -nro TYPE {SYS}"), sys), (format!("lsblk -nro TYPE {HOME}"), home)]
}

fn with_types(exec: Scripted, types: [(String, &'static str); 2]) -> Scripted {
    let owned: Vec<(String, &str)> = types.to_vec();
    let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    exec.outputs(&refs)
}

#[test]
fn i3_partprobe_that_keeps_failing_fails_the_step_in_real_mode() {
    let dir = real_root();
    let exec = with_types(
        Scripted::new(dir.path(), true).failing(&format!("partprobe {SYS}"), usize::MAX),
        lsblk_types("disk\npart\npart\n", "disk\npart\n"),
    );
    let (res, t) = partition_in_real_mode(exec, dir.path());
    let err = res.unwrap_err();
    assert!(err.contains("partprobe") || err.contains("partition table"), "{err}");
    assert_eq!(t.lines().filter(|l| *l == format!("$ partprobe {SYS}")).count(), 3, "{t}");
    assert!(!t.contains(&format!("wipefs --all --force {HOME}")), "{t}");
}

#[test]
fn i3_partprobe_that_recovers_on_a_retry_is_accepted() {
    let dir = real_root();
    let exec = with_types(
        Scripted::new(dir.path(), true).failing(&format!("partprobe {SYS}"), 2),
        lsblk_types("disk\npart\npart\n", "disk\npart\n"),
    );
    let (res, t) = partition_in_real_mode(exec, dir.path());
    assert!(res.is_ok(), "{res:?}\n{t}");
    assert_eq!(t.lines().filter(|l| *l == format!("$ partprobe {SYS}")).count(), 3, "{t}");
}

#[test]
fn i3_stale_partitions_in_the_kernel_fail_the_step() {
    let dir = real_root();
    // The kernel still lists the old table's three partitions.
    let exec = with_types(Scripted::new(dir.path(), true), lsblk_types("disk\npart\npart\npart\n", "disk\npart\n"));
    let (res, t) = partition_in_real_mode(exec, dir.path());
    let err = res.unwrap_err();
    assert!(err.contains("3") && err.contains("2"), "{err}");
    assert!(!t.contains(&format!("wipefs --all --force {HOME}")), "{t}");
}

#[test]
fn i3_simulation_still_continues_after_a_partprobe_failure() {
    let p = plan();
    let c = ctx(p.clone(), true);
    let mut exec = Scripted::new(FixtureRoot.path(), false).failing(&format!("partprobe {SYS}"), usize::MAX);
    let res = run(&c, &secrets(&p), &mut exec, &Log::memory(), None);
    assert!(res.is_ok(), "{res:?}");
}

fn preflight_in_real_mode(edit: impl FnOnce(&Path)) -> (Result<(), String>, String) {
    let dir = real_root();
    edit(dir.path());
    let p = plan();
    let (c, s) = (real_ctx(&p, dir.path()), secrets(&p));
    let mut exec = Scripted::new(dir.path(), true);
    let log = Log::memory();
    let res = run(&c, &s, &mut exec, &log, None).map(|_| ()).map_err(|f| format!("{:?}: {}", f.step, f.error));
    (res, exec.transcript())
}

#[test]
fn i4_preflight_refuses_a_busy_mnt_and_cleanup_leaves_it_alone() {
    for mounts in ["/dev/sdc1 /mnt vfat rw 0 0\n", "/dev/sdc1 /mnt/backup vfat rw 0 0\n"] {
        let (res, t) = preflight_in_real_mode(|r| std::fs::write(r.join("proc/mounts"), mounts).unwrap());
        let err = res.unwrap_err();
        assert!(err.starts_with("Preflight: ") && err.contains("/mnt"), "{err}");
        assert!(!t.contains("umount") && !t.contains("cryptsetup") && !t.contains("wipefs"), "{t}");
    }
}

#[test]
fn i4_preflight_refuses_leftover_mappers() {
    for name in ["flux-root", "flux-home"] {
        let (res, t) = preflight_in_real_mode(|r| std::fs::write(r.join("dev/mapper").join(name), "").unwrap());
        let err = res.unwrap_err();
        assert!(err.starts_with("Preflight: ") && err.contains(&format!("/dev/mapper/{name}")), "{err}");
        assert!(!t.contains("cryptsetup close") && !t.contains("wipefs"), "{t}");
    }
}

#[test]
fn i4_clean_live_system_passes_preflight() {
    // Fails later (the fake system has no partition types to list), but never at preflight.
    let (res, _) = preflight_in_real_mode(|_| {});
    assert!(!res.as_ref().is_err_and(|e| e.starts_with("Preflight")), "{res:?}");
}

const IMAGE: &str = "/run/archiso/bootmnt/arch/x86_64/airootfs.sfs";
const PAYLOAD_READ: &str = "find /flux /firstboot -type f -exec sha256sum -- '{}' +";

fn sha(c: char) -> String {
    c.to_string().repeat(128)
}

/// The fake live system of `real_root` with archiso's checksum of the live image under `base`.
fn with_checksum(r: &Path, base: &str, hash: &str) {
    let dir = r.join("run/archiso/bootmnt").join(base).join("x86_64");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("airootfs.sha512"), format!("{hash}  airootfs.sfs\n")).unwrap();
}

/// Preflight in real mode on `real_root`, edited, with `exec` set up by `script`.
fn medium_run(edit: impl FnOnce(&Path), script: impl FnOnce(Scripted) -> Scripted) -> (Result<(), String>, String) {
    let dir = real_root();
    edit(dir.path());
    let p = plan();
    let (c, s) = (real_ctx(&p, dir.path()), secrets(&p));
    let mut exec = script(Scripted::new(dir.path(), true));
    let res =
        run(&c, &s, &mut exec, &Log::memory(), None).map(|_| ()).map_err(|f| format!("{:?}: {}", f.step, f.error));
    (res, exec.transcript())
}

#[test]
fn medium_whose_image_matches_its_checksum_passes() {
    let read = format!("sha512sum -- {IMAGE}");
    let out = format!("{}  {IMAGE}\n", sha('A'));
    let (res, t) = medium_run(|r| with_checksum(r, "arch", &sha('a')), |e| e.outputs(&[(read.as_str(), out.as_str())]));
    assert!(!res.as_ref().is_err_and(|e| e.starts_with("Preflight")), "{res:?}");
    in_order(&t, &[format!("? {PAYLOAD_READ}"), format!("? {read}"), "wipefs".into()]);
}

#[test]
fn medium_whose_image_differs_from_its_checksum_stops_before_the_disks() {
    let read = format!("sha512sum -- {IMAGE}");
    let out = format!("{}  {IMAGE}\n", sha('b'));
    let (res, t) = medium_run(|r| with_checksum(r, "arch", &sha('a')), |e| e.outputs(&[(read.as_str(), out.as_str())]));
    let err = res.unwrap_err();
    assert!(err.starts_with("Preflight: the installation medium is damaged"), "{err}");
    assert!(
        err.contains("does not match its checksum") && err.contains("write the ISO to the USB stick again"),
        "{err}"
    );
    assert!(!t.contains("wipefs") && !t.contains("umount"), "{t}");
}

#[test]
fn medium_that_cannot_be_read_stops_before_the_disks() {
    let read = format!("sha512sum -- {IMAGE}");
    let (res, t) = medium_run(|r| with_checksum(r, "arch", &sha('a')), |e| e.failing(&read, 1));
    let err = res.unwrap_err();
    assert!(err.contains("the installation medium is damaged: cannot read") && err.contains(IMAGE), "{err}");
    assert!(!t.contains("wipefs"), "{t}");
}

#[test]
fn medium_is_found_under_the_command_line_basedir() {
    let image = "/run/archiso/bootmnt/flux/x86_64/airootfs.sfs";
    let edit = |r: &Path| {
        with_checksum(r, "flux", &sha('c'));
        std::fs::write(r.join("proc/cmdline"), "initrd=x archisobasedir=flux archisosearchuuid=1\n").unwrap();
    };
    let (res, t) = medium_run(edit, |e| e);
    assert!(res.unwrap_err().contains(&format!("{image} does not match")), "{t}");
    assert!(t.contains(&format!("? sha512sum -- {image}")), "{t}");
}

#[test]
fn unreadable_installer_files_stop_preflight_before_the_slow_check() {
    let (res, t) = medium_run(|r| with_checksum(r, "arch", &sha('a')), |e| e.failing(PAYLOAD_READ, 1));
    let err = res.unwrap_err();
    assert!(err.starts_with("Preflight: cannot read the installer's files from the live system"), "{err}");
    assert!(!t.contains("sha512sum") && !t.contains("wipefs"), "{t}");
}

#[test]
fn simulation_continues_past_a_damaged_medium() {
    let p = plan();
    let dir = real_root();
    with_checksum(dir.path(), "arch", &sha('a'));
    let c = real_ctx(&p, dir.path());
    let mut exec = Scripted::new(dir.path(), false);
    let log = Log::memory();
    let res = run(&c, &secrets(&p), &mut exec, &log, None);
    assert!(!res.is_err_and(|f| f.step == Step::Preflight));
    assert!(log.text().contains("Simulation: continuing despite the problem above."), "{}", log.text());
}

#[test]
fn i4_cleanup_undoes_only_what_this_run_did() {
    let p = plan();
    let c = ctx(p.clone(), true);
    // Format fails: both volumes were opened by this run, nothing was mounted.
    let mut exec = SimExec::new(FixtureRoot.path()).fail_on("mkfs.btrfs");
    run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap_err();
    let t = exec.transcript();
    assert!(!t.contains("umount"), "{t}");
    assert!(t.ends_with("$ cryptsetup close flux-home\n$ cryptsetup close flux-root"), "{t}");
    // luksFormat of /home fails: only the root volume is open.
    let mut exec = SimExec::new(FixtureRoot.path())
        .fail_on(&format!("cryptsetup luksFormat --type luks2 --batch-mode --key-file=- {HOME}"));
    run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap_err();
    let t = exec.transcript();
    assert!(!t.contains("umount") && !t.contains("close flux-home"), "{t}");
    assert!(t.ends_with("$ cryptsetup close flux-root"), "{t}");
    // Partitioning fails: nothing to undo.
    let mut exec = SimExec::new(FixtureRoot.path()).fail_on("sgdisk --zap-all");
    run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap_err();
    let t = exec.transcript();
    assert!(!t.contains("umount") && !t.contains("cryptsetup close"), "{t}");
}

#[test]
fn i5_pacstrap_names_mkinitcpio() {
    for distro in [Distro::Arch, Distro::Cachyos] {
        let mut p = plan();
        p.distro = distro;
        let t = sim(&p, None);
        let line = t.lines().find(|l| l.starts_with("$ pacstrap")).unwrap();
        assert!(line.split(' ').any(|w| w == "mkinitcpio"), "{line}");
    }
}

#[test]
fn deferred_failed_second_visudo_removes_the_real_sudoers_file() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let c = ctx(p.clone(), true);
    let mut exec =
        Scripted::new(FixtureRoot.path(), false).failing("arch-chroot /mnt visudo -cf /etc/sudoers.d/10-wheel", 1);
    let err = run(&c, &secrets(&p), &mut exec, &Log::memory(), None).unwrap_err();
    assert_eq!(err.step, Step::Users);
    in_order(
        &exec.transcript(),
        &[
            "$ arch-chroot /mnt visudo -cf /etc/sudoers.d/10-wheel\n".into(),
            "$ arch-chroot /mnt rm -f /etc/sudoers.d/10-wheel /etc/sudoers.d/10-wheel.tmp".into(),
        ],
    );
}

#[test]
fn i6_wipe_refuses_a_link_that_leads_to_another_disk_in_real_mode() {
    let dir = real_root();
    let link = dir.path().join(SYS.trim_start_matches('/'));
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("../../sdb", &link).unwrap();
    let exec = with_types(Scripted::new(dir.path(), true), lsblk_types("disk\npart\npart\n", "disk\npart\n"));
    let (res, t) = partition_in_real_mode(exec, dir.path());
    let err = res.unwrap_err();
    assert!(err.contains("/dev/sdb") && err.contains("/dev/nvme0n1") && err.contains("nothing was erased"), "{err}");
    assert!(!t.contains("wipefs") && !t.contains("sgdisk") && !t.contains("lsblk"), "{t}");
}

#[test]
fn i6_wipe_accepts_the_link_of_the_disk_shown() {
    let dir = real_root();
    let exec = with_types(Scripted::new(dir.path(), true), lsblk_types("disk\npart\npart\n", "disk\npart\n"));
    let (res, t) = partition_in_real_mode(exec, dir.path());
    assert!(res.is_ok(), "{res:?}\n{t}");
    in_order(&t, &[format!("$ wipefs --all --force {SYS}"), format!("$ wipefs --all --force {HOME}")]);
}

#[test]
fn deferred_a_retry_still_removes_the_firmware_entries_of_the_first_erased_system() {
    let p = arch_ext4(Bootloader::SystemdBoot);
    let mut c = ctx(p.clone(), true);
    // The first run erased the old system (0a1b-02); this run only finds the first run's partition (ffee-01).
    c.erased_partuuids = vec!["0a1b-02".into()];
    let mut exec = SimExec::new(FixtureRoot.path()).with_outputs(HashMap::from([
        (format!("lsblk -nro PARTUUID {SYS}"), "FFEE-01\n0a1b-02\n".to_string()),
        (
            "efibootmgr -v".to_string(),
            "Boot0001* Old\tHD(1,GPT,0a1b-02,0x800)\nBoot0003* First try\tHD(1,GPT,ffee-01,0x800)\nBoot0004* USB\tHD(1,GPT,9999,0x800)\n".to_string(),
        ),
    ]));
    let (tx, rx) = channel();
    run(&c, &secrets(&p), &mut exec, &Log::memory(), Some(&tx)).unwrap();
    drop(tx);
    let t = exec.transcript();
    assert!(t.contains("$ efibootmgr --bootnum 0001 --delete-bootnum"), "{t}");
    assert!(t.contains("$ efibootmgr --bootnum 0003 --delete-bootnum"), "{t}");
    assert!(!t.contains("--bootnum 0004"), "{t}");
    let events: Vec<Progress> = rx.iter().collect();
    let erased = events.iter().find_map(|e| if let Progress::Erased(v) = e { Some(v.clone()) } else { None });
    assert_eq!(erased, Some(vec!["0a1b-02".to_string(), "ffee-01".to_string()]));
    let at = |want: &dyn Fn(&Progress) -> bool| events.iter().position(want).unwrap();
    assert!(at(&|e| matches!(e, Progress::Erased(_))) < at(&|e| matches!(e, Progress::Finished(Step::Partition, _))));
}

#[test]
fn deferred_erased_partuuids_reach_the_app_even_when_partitioning_fails() {
    let p = plan();
    let c = ctx(p.clone(), true);
    let mut exec = SimExec::new(FixtureRoot.path())
        .with_outputs(HashMap::from([(format!("lsblk -nro PARTUUID {SYS}"), "aa-01\n".to_string())]))
        .fail_on(&format!("sgdisk --zap-all {HOME}"));
    let (tx, rx) = channel();
    let err = run(&c, &secrets(&p), &mut exec, &Log::memory(), Some(&tx)).unwrap_err();
    drop(tx);
    assert_eq!(err.step, Step::Partition);
    let events: Vec<Progress> = rx.iter().collect();
    let n = events.len();
    assert_eq!(events[n - 2], Progress::Erased(vec!["aa-01".into()]));
    assert!(matches!(events[n - 1], Progress::Failed(_)));
}
