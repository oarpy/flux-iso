//! Partition addressing and the btrfs layout.

use crate::engine::{LUKS_HOME, LUKS_ROOT};
use crate::plan::{DiskId, Plan};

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
}
