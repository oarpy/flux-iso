//! Checks before anything is changed.

use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::{Ctx, LUKS_HOME, LUKS_ROOT, TARGET, exec::ExecMode};
use crate::mode::{Mode, SimReason};
use crate::plan::validate::validate_plan;
use crate::plan::{Distro, Filesystem};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// Whether `name` is an executable file in one of the `path_var` directories.
pub fn on_path(path_var: &str, name: &str) -> bool {
    path_var.split(':').filter(|d| !d.is_empty()).any(|d| {
        std::fs::metadata(Path::new(d).join(name)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

pub fn problems(ctx: &Ctx, has_command: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let f = &ctx.facts;
    if !f.root {
        out.push("not running as root".to_string());
    }
    if !f.live_iso {
        out.push("not running from the live ISO (/run/archiso missing)".to_string());
    }
    if !f.uefi {
        out.push("the system did not boot in UEFI mode".to_string());
    }
    if !f.online {
        out.push("no network connection".to_string());
    }
    let mut commands = vec![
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
    ];
    match ctx.plan.filesystem {
        Filesystem::Btrfs => commands.extend(["mkfs.btrfs", "btrfs"]),
        Filesystem::Ext4 => commands.push("mkfs.ext4"),
    }
    if ctx.plan.encrypt {
        commands.push("cryptsetup");
    }
    if ctx.plan.distro == Distro::Cachyos {
        commands.extend(["pacman-key", "pacman"]);
    }
    for c in commands {
        if !has_command(c) {
            out.push(format!("missing command: {c}"));
        }
    }
    out
}

/// What already sits where the install goes: anything mounted at or below `/mnt`, and leftover LUKS mappers with
/// the names the engine uses. `mounts` is `/proc/mounts` (`None`: unreadable).
pub fn target_problems(mounts: Option<&str>, mapper_exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    match mounts {
        None => out.push("cannot read /proc/mounts to check that /mnt is free".to_string()),
        Some(m) => {
            let below = format!("{TARGET}/");
            for point in m.lines().filter_map(|l| l.split_whitespace().nth(1)) {
                if point == TARGET || point.starts_with(&below) {
                    out.push(format!("something is mounted at {point}; unmount it first"));
                }
            }
        }
    }
    for name in [LUKS_ROOT, LUKS_HOME] {
        let path = format!("/dev/mapper/{name}");
        if mapper_exists(&path) {
            out.push(format!("{path} is already open; close it first"));
        }
    }
    out
}

pub fn run(job: &mut Job) -> StepResult {
    let ctx = job.ctx;
    if let Some(inv) = &ctx.inventory {
        let mode = if job.sim() { Mode::Simulation(SimReason::DryRunFlag) } else { Mode::Real };
        let bad = validate_plan(&ctx.plan, inv, &mode);
        if !bad.is_empty() {
            let text = bad.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>().join("; ");
            job.note(&format!("Preflight: the plan is not valid: {text}"));
            return Err(StepError(format!("the plan is not valid: {text}")));
        }
    }
    let mut found = problems(ctx, &|c| on_path(&ctx.facts.path, c));
    found.extend(target_problems(job.read("/proc/mounts").as_deref(), &|p| job.exists(p)));
    if found.is_empty() {
        job.note("Preflight checks passed.");
    } else {
        for p in &found {
            job.note(&format!("Preflight: {p}"));
        }
        if job.exec.mode() == ExecMode::Real {
            return Err(StepError(found.join("; ")));
        }
        job.note("Simulation: continuing despite the problems above.");
    }
    if let Err(e) = job.run("timedatectl", &["set-ntp", "true"]) {
        job.note(&format!("warning: could not enable NTP in the live system: {}", e.0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Ctx, Facts};
    use crate::plan::{Bootloader, Compositor, DiskId, Plan};
    use crate::probe::gpu::NvidiaSetup;
    use crate::probe::system::{CpuLevel, CpuVendor};

    fn ctx(fs: Filesystem, encrypt: bool, distro: Distro) -> Ctx {
        let plan = Plan {
            version: 1,
            distro,
            locale: "en_US.UTF-8".into(),
            keymap: "us".into(),
            timezone: "UTC".into(),
            system_disk: DiskId("/dev/disk/by-id/sys".into()),
            home_disk: None,
            root_size_gib: None,
            filesystem: fs,
            encrypt,
            bootloader: Bootloader::SystemdBoot,
            hostname: "h".into(),
            username: "u".into(),
            compositor: Compositor::Hyprland,
            optional_pkgs: vec![],
        };
        Ctx {
            plan,
            cpu_level: CpuLevel::V3,
            cpu_vendor: CpuVendor::Intel,
            nvidia: NvidiaSetup::None,
            flux_dir: "/flux".into(),
            firstboot_dir: "/fb".into(),
            facts: Facts { root: false, live_iso: false, uefi: false, online: false, path: String::new() },
            inventory: None,
            erased_partuuids: vec![],
        }
    }

    #[test]
    fn everything_missing_is_listed() {
        let p = problems(&ctx(Filesystem::Btrfs, true, Distro::Cachyos), &|_| false);
        let mut want: Vec<String> = [
            "not running as root",
            "not running from the live ISO (/run/archiso missing)",
            "the system did not boot in UEFI mode",
            "no network connection",
        ]
        .map(String::from)
        .into();
        for c in "wipefs sgdisk partprobe udevadm mkfs.fat pacstrap genfstab arch-chroot blkid mount umount efibootmgr lsblk mkfs.btrfs btrfs cryptsetup pacman-key pacman".split(' ') {
            want.push(format!("missing command: {c}"));
        }
        assert_eq!(p, want);
    }

    #[test]
    fn ext4_arch_unencrypted_needs_fewer_commands() {
        let p = problems(&ctx(Filesystem::Ext4, false, Distro::Arch), &|_| false);
        assert!(p.contains(&"missing command: mkfs.ext4".to_string()));
        for c in ["mkfs.btrfs", "btrfs", "cryptsetup", "pacman-key"] {
            assert!(!p.iter().any(|l| l.ends_with(c)), "{c}");
        }
    }

    #[test]
    fn all_good_has_no_problems() {
        let mut c = ctx(Filesystem::Btrfs, false, Distro::Arch);
        c.facts = Facts { root: true, live_iso: true, uefi: true, online: true, path: String::new() };
        assert!(problems(&c, &|_| true).is_empty());
    }

    #[test]
    fn target_problems_cover_mnt_and_the_mappers() {
        let none = |_: &str| false;
        assert!(target_problems(Some("proc /proc proc rw 0 0\n/dev/sdc1 /mnt2 vfat rw 0 0\n"), &none).is_empty());
        assert_eq!(
            target_problems(Some("/dev/sdc1 /mnt vfat rw 0 0\n/dev/sdd1 /mnt/usb vfat rw 0 0\n"), &none),
            ["something is mounted at /mnt; unmount it first", "something is mounted at /mnt/usb; unmount it first"]
        );
        assert_eq!(target_problems(None, &none), ["cannot read /proc/mounts to check that /mnt is free"]);
        let both = |_: &str| true;
        assert_eq!(
            target_problems(Some(""), &both),
            [
                "/dev/mapper/flux-root is already open; close it first",
                "/dev/mapper/flux-home is already open; close it first"
            ]
        );
    }

    #[test]
    fn on_path_finds_executables_only() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plain = dir.path().join("data");
        std::fs::write(&plain, "x").unwrap();
        let var = format!("/nonexistent::{}", dir.path().display());
        assert!(on_path(&var, "tool"));
        assert!(!on_path(&var, "data"));
        assert!(!on_path(&var, "absent"));
        assert!(!on_path("", "tool"));
    }
}
