//! Partition addressing and the btrfs layout.

use crate::engine::{LUKS_HOME, LUKS_ROOT};
use crate::plan::{DiskId, Filesystem, Plan};

/// `<stable id>-part<n>`, never a kernel name.
pub fn part(disk: &DiskId, n: u8) -> String {
    format!("{}-part{n}", disk.0)
}

/// End of a partition for sgdisk: `0` (rest of the disk) or `+<n>G`.
pub fn end_spec(root_size_gib: Option<u64>) -> String {
    match root_size_gib {
        None => "0".to_string(),
        Some(n) => format!("+{n}G"),
    }
}

/// `(name, mount point)`; `@home` is left out when `/home` has its own disk.
pub fn btrfs_subvolumes(home_disk: bool) -> Vec<(&'static str, &'static str)> {
    let mut v = vec![("@", "/")];
    if !home_disk {
        v.push(("@home", "/home"));
    }
    v.extend([("@log", "/var/log"), ("@pkg", "/var/cache/pacman/pkg"), ("@snapshots", "/.snapshots")]);
    v
}

pub fn root_device(plan: &Plan) -> String {
    if plan.encrypt { format!("/dev/mapper/{LUKS_ROOT}") } else { part(&plan.system_disk, 2) }
}

pub fn home_device(plan: &Plan) -> Option<String> {
    let disk = plan.home_disk.as_ref()?;
    Some(if plan.encrypt { format!("/dev/mapper/{LUKS_HOME}") } else { part(disk, 1) })
}

/// mkinitcpio HOOKS for an encrypted root (systemd initramfs with `sd-encrypt`).
pub const LUKS_HOOKS: &str =
    "base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck";
const PLAIN_HOOKS: &str =
    "base udev autodetect microcode modconf kms keyboard keymap consolefont block filesystems fsck";
const NVIDIA_MODULES: &str = "nvidia nvidia_modeset nvidia_uvm nvidia_drm";
pub const MODESET: &str = "nvidia_drm.modeset=1";

/// The mkinitcpio drop-in (`/etc/mkinitcpio.conf.d/flux-iso.conf`); `None` when the defaults do.
/// Arch's NVIDIA module goes in the initramfs early, so `kms` is dropped from the hooks.
pub fn mkinitcpio_dropin(encrypt: bool, arch_nvidia: bool) -> Option<String> {
    if !encrypt && !arch_nvidia {
        return None;
    }
    let base = if encrypt { LUKS_HOOKS } else { PLAIN_HOOKS };
    let hooks: Vec<&str> = base.split(' ').filter(|h| !(arch_nvidia && *h == "kms")).collect();
    let mut out = String::new();
    if arch_nvidia {
        out.push_str(&format!("MODULES=({NVIDIA_MODULES})\n"));
    }
    out.push_str(&format!("HOOKS=({})\n", hooks.join(" ")));
    Some(out)
}

/// How the kernel finds the root: the filesystem UUID, or the LUKS partition UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootRef {
    Uuid(String),
    Luks(String),
}

/// Kernel command line of the installed system.
pub fn cmdline(fs: Filesystem, root: &RootRef, modeset: bool) -> String {
    let mut s = match root {
        RootRef::Uuid(u) => format!("root=UUID={u}"),
        RootRef::Luks(u) => format!("rd.luks.name={u}={LUKS_ROOT} root=/dev/mapper/{LUKS_ROOT}"),
    };
    if fs == Filesystem::Btrfs {
        s.push_str(" rootflags=subvol=@");
    }
    s.push_str(" rw");
    if modeset {
        s.push(' ');
        s.push_str(MODESET);
    }
    s
}

/// The value of `GRUB_CMDLINE_LINUX` (GRUB itself adds `root=` and the btrfs subvolume).
pub fn grub_cmdline_linux(luks_uuid: Option<&str>, modeset: bool) -> String {
    let mut parts = vec![];
    if let Some(u) = luks_uuid {
        parts.push(format!("rd.luks.name={u}={LUKS_ROOT}"));
    }
    if modeset {
        parts.push(MODESET.to_string());
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_specs() {
        assert_eq!(end_spec(None), "0");
        assert_eq!(end_spec(Some(100)), "+100G");
    }

    #[test]
    fn home_disk_drops_the_home_subvolume() {
        assert!(btrfs_subvolumes(false).iter().any(|(n, _)| *n == "@home"));
        assert!(!btrfs_subvolumes(true).iter().any(|(n, _)| *n == "@home"));
        assert_eq!(btrfs_subvolumes(true).len(), 4);
    }

    #[test]
    fn partitions_use_the_stable_id() {
        assert_eq!(part(&DiskId("/dev/disk/by-id/x".into()), 2), "/dev/disk/by-id/x-part2");
    }

    #[test]
    fn kernel_command_lines() {
        use RootRef::*;
        assert_eq!(cmdline(Filesystem::Ext4, &Uuid("abc".into()), false), "root=UUID=abc rw");
        assert_eq!(
            cmdline(Filesystem::Btrfs, &Luks("L".into()), false),
            "rd.luks.name=L=flux-root root=/dev/mapper/flux-root rootflags=subvol=@ rw"
        );
        assert_eq!(cmdline(Filesystem::Ext4, &Uuid("abc".into()), true), "root=UUID=abc rw nvidia_drm.modeset=1");
        assert_eq!(grub_cmdline_linux(Some("L"), true), "rd.luks.name=L=flux-root nvidia_drm.modeset=1");
        assert_eq!(grub_cmdline_linux(None, false), "");
        assert_eq!(grub_cmdline_linux(None, true), "nvidia_drm.modeset=1");
    }

    #[test]
    fn mkinitcpio_dropins() {
        assert_eq!(mkinitcpio_dropin(false, false), None);
        assert_eq!(
            mkinitcpio_dropin(true, false).unwrap(),
            "HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck)\n"
        );
        let both = mkinitcpio_dropin(true, true).unwrap();
        assert!(both.starts_with("MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\nHOOKS=("));
        assert!(!both.contains("kms") && both.contains("sd-encrypt"));
        assert_eq!(
            mkinitcpio_dropin(false, true).unwrap(),
            "MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\nHOOKS=(base udev autodetect microcode modconf keyboard keymap consolefont block filesystems fsck)\n"
        );
    }
}
