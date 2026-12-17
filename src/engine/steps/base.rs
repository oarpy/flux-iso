//! Repositories, packages and fstab.

use crate::distro::{self, cachyos};
use crate::engine::exec::FileBody;
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::{Ctx, TARGET};
use crate::plan::{Bootloader, Distro, Filesystem};
use crate::probe::gpu::NvidiaSetup;
use crate::probe::system::CpuVendor;

const LIVE_CONF: &str = "/etc/pacman.conf";

/// Everything `pacstrap` installs, in order and without repeats.
pub fn packages(ctx: &Ctx) -> Vec<String> {
    let plan = &ctx.plan;
    let mut list: Vec<&str> = distro::base_packages(plan.distro).to_vec();
    // Named, so `pacstrap` never picks another `initramfs` provider: step 9 runs `mkinitcpio -P`.
    list.push("mkinitcpio");
    list.push("dosfstools");
    list.push(match plan.filesystem {
        Filesystem::Ext4 => "e2fsprogs",
        Filesystem::Btrfs => "btrfs-progs",
    });
    if plan.bootloader == Bootloader::Grub {
        list.extend(["grub", "efibootmgr"]);
    }
    match ctx.cpu_vendor {
        CpuVendor::Intel => list.push("intel-ucode"),
        CpuVendor::Amd => list.push("amd-ucode"),
        CpuVendor::Other => {}
    }
    match ctx.nvidia {
        NvidiaSetup::ArchOpen => list.extend(["nvidia-open", "nvidia-utils"]),
        NvidiaSetup::CachyosChwd => list.push("chwd"),
        NvidiaSetup::None => {}
    }
    list.extend(distro::compositor_package(plan.compositor));
    list.push("sddm");
    list.extend(distro::FIRSTBOOT_PACKAGES);
    let mut seen = std::collections::HashSet::new();
    list.into_iter().filter(|p| seen.insert(*p)).map(String::from).collect()
}

fn config(conf: &str, job: &Job) -> Result<String, StepError> {
    cachyos::config_for(conf, job.ctx.cpu_level).map_err(StepError)
}

fn with_newline(mut s: String) -> String {
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

pub fn repositories(job: &mut Job) -> StepResult {
    if job.ctx.plan.distro != Distro::Cachyos {
        job.note("Arch Linux: no extra repositories.");
        return Ok(());
    }
    let level = job.ctx.cpu_level;
    job.note(&format!("CachyOS repositories for CPU level: {level:?}"));
    let Some(conf) = job.read(LIVE_CONF) else {
        return Err(StepError(format!("cachyos: cannot read {LIVE_CONF}")));
    };
    job.run("pacman-key", &["--recv-keys", cachyos::KEY, "--keyserver", cachyos::KEYSERVER])?;
    job.run("pacman-key", &["--lsign-key", cachyos::KEY])?;
    let bootstrap = with_repos_text(&conf, &format!("[cachyos]\nServer = {}", cachyos::BOOTSTRAP_SERVER))?;
    job.write_live(LIVE_CONF, 0o644, FileBody::text(bootstrap))?;
    let mut args = vec!["-Sy", "--noconfirm", "--needed"];
    args.extend(cachyos::BOOTSTRAP_PACKAGES);
    job.run("pacman", &args)?;
    let content = config(&conf, job)?;
    job.write_live(LIVE_CONF, 0o644, FileBody::text(with_newline(content)))?;
    job.run("pacman", &["-Sy"])
}

fn with_repos_text(conf: &str, block: &str) -> Result<String, StepError> {
    crate::distro::pacman_conf::with_repos(conf, block).map(with_newline).map_err(StepError)
}

pub fn packages_step(job: &mut Job) -> StepResult {
    let list = packages(job.ctx);
    let distro = job.ctx.plan.distro;
    let mut args: Vec<&str> = vec![];
    if !distro::host_keyring(distro) {
        args.push("-K");
    }
    args.push(TARGET);
    args.extend(list.iter().map(String::as_str));
    job.run("pacstrap", &args)?;

    if distro == Distro::Cachyos {
        let target_conf = format!("{TARGET}{LIVE_CONF}");
        let conf = match job.read(&target_conf) {
            Some(c) => c,
            None if job.sim() => {
                job.read(LIVE_CONF).ok_or_else(|| StepError(format!("cachyos: cannot read {LIVE_CONF}")))?
            }
            None => return Err(StepError(format!("cachyos: {target_conf} not found"))),
        };
        let content = config(&conf, job)?;
        job.write(LIVE_CONF, 0o644, FileBody::text(with_newline(content)))?;
        job.chroot(&["pacman-key", "--populate", "archlinux", "cachyos"])?;
    }
    if job.ctx.nvidia == NvidiaSetup::CachyosChwd {
        job.chroot(&["chwd", "-a"])?;
    }
    Ok(())
}

pub fn fstab(job: &mut Job) -> StepResult {
    let out = job.output("genfstab", &["-U", TARGET])?;
    if !job.sim() && out.trim().is_empty() {
        return Err(StepError("fstab: genfstab produced nothing".into()));
    }
    job.write("/etc/fstab", 0o644, FileBody::text(with_newline(out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Facts;
    use crate::plan::{Compositor, DiskId, Plan};
    use crate::probe::system::CpuLevel;

    fn ctx(
        distro: Distro,
        fs: Filesystem,
        boot: Bootloader,
        vendor: CpuVendor,
        comp: Compositor,
        nv: NvidiaSetup,
    ) -> Ctx {
        let plan = Plan {
            version: 1,
            distro,
            locale: "en_US.UTF-8".into(),
            keymap: "us".into(),
            timezone: "UTC".into(),
            system_disk: DiskId("/dev/disk/by-id/x".into()),
            home_disk: None,
            root_size_gib: None,
            filesystem: fs,
            encrypt: false,
            bootloader: boot,
            hostname: "flux".into(),
            username: "rao".into(),
            compositor: comp,
            optional_pkgs: vec![],
        };
        Ctx {
            plan,
            cpu_level: CpuLevel::V3,
            cpu_vendor: vendor,
            nvidia: nv,
            flux_dir: "/flux".into(),
            firstboot_dir: "/firstboot".into(),
            facts: Facts { root: true, live_iso: true, uefi: true, online: true, path: String::new() },
            inventory: None,
            erased_partuuids: vec![],
        }
    }

    #[test]
    fn arch_ext4_sway() {
        let c = ctx(
            Distro::Arch,
            Filesystem::Ext4,
            Bootloader::SystemdBoot,
            CpuVendor::Intel,
            Compositor::Sway,
            NvidiaSetup::None,
        );
        assert_eq!(
            packages(&c),
            [
                "base",
                "linux",
                "linux-firmware",
                "sudo",
                "networkmanager",
                "nano",
                "man-db",
                "mkinitcpio",
                "dosfstools",
                "e2fsprogs",
                "intel-ucode",
                "sway",
                "sddm",
                "cage",
                "foot",
                "git",
                "ttf-iosevka-nerd",
                "polkit"
            ]
        );
    }

    #[test]
    fn cachyos_btrfs_grub_amd_mango_chwd() {
        let c = ctx(
            Distro::Cachyos,
            Filesystem::Btrfs,
            Bootloader::Grub,
            CpuVendor::Amd,
            Compositor::Mango,
            NvidiaSetup::CachyosChwd,
        );
        let p = packages(&c);
        for want in ["btrfs-progs", "grub", "efibootmgr", "amd-ucode", "chwd", "linux-cachyos"] {
            assert!(p.iter().any(|x| x == want), "{want}");
        }
        assert!(!p.iter().any(|x| x == "nvidia-open" || x == "mango" || x == "hyprland"));
    }

    #[test]
    fn arch_open_and_other_cpu() {
        let c = ctx(
            Distro::Arch,
            Filesystem::Ext4,
            Bootloader::SystemdBoot,
            CpuVendor::Other,
            Compositor::Niri,
            NvidiaSetup::ArchOpen,
        );
        let p = packages(&c);
        assert!(p.iter().any(|x| x == "nvidia-open") && p.iter().any(|x| x == "nvidia-utils"));
        assert!(!p.iter().any(|x| x.ends_with("-ucode")));
        let mut seen = std::collections::HashSet::new();
        assert!(p.iter().all(|x| seen.insert(x)));
    }
}
