//! Installable disks from `lsblk -J` output, with stable ids and availability.

use super::Runner;
use crate::plan::DiskId;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

pub const MIN_DISK_BYTES: u64 = 20 * 1024 * 1024 * 1024;

pub const LSBLK_ARGS: [&str; 5] =
    ["--json", "--bytes", "--tree", "-o", "NAME,PATH,TYPE,SIZE,RO,TRAN,MODEL,FSTYPE,MOUNTPOINTS"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub id: DiskId,
    pub dev: PathBuf,
    pub model: String,
    pub size_bytes: u64,
    pub transport: String,
    pub contents: Vec<String>,
    pub availability: Availability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    InUse(InUse),
    Excluded(Excluded),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InUse {
    Mounted(String),
    Swap,
    OpenVolume(String),
    InstallMedium,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Excluded {
    TooSmall,
    ReadOnly,
    NoStableId,
}

const PREFERRED_PREFIXES: [&str; 6] = ["ata-", "nvme-", "scsi-", "usb-", "virtio-", "mmc-"];

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// Stable link for `dev`: a by-id link with a known prefix, then any other by-id link, then by-path;
/// never a partition link. Within a tier the lexicographically smallest link wins.
pub fn stable_id(links: &[(PathBuf, PathBuf)], dev: &Path) -> Option<DiskId> {
    let tier = |link: &Path| -> Option<u8> {
        let dir = link.parent().map(file_name)?;
        let name = file_name(link);
        match dir {
            "by-id" if PREFERRED_PREFIXES.iter().any(|p| name.starts_with(p)) => Some(0),
            "by-id" => Some(1),
            "by-path" => Some(2),
            _ => None,
        }
    };
    links
        .iter()
        .filter(|(link, target)| target == dev && !is_partition_link(file_name(link)))
        .filter_map(|(link, _)| tier(link).map(|t| (t, link)))
        .min()
        .map(|(_, link)| DiskId(link.to_string_lossy().into_owned()))
}

/// `...-part<digits>`: the udev link of a partition (`usb-X-part-0:0` is a disk).
fn is_partition_link(name: &str) -> bool {
    name.rsplit_once("-part").is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn as_u64(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// lsblk prints `ro` as a bool, or as "0"/"1" on older util-linux.
fn as_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim(), "1" | "true"),
        _ => false,
    }
}

fn as_str(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// `mountpoints` (array, possibly with nulls) on current lsblk, `mountpoint` on older ones.
fn mountpoints(node: &Value) -> Vec<&str> {
    match node.get("mountpoints") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => as_str(node.get("mountpoint")).into_iter().collect(),
    }
}

/// The node and all its descendants, depth first.
fn descendants<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(node);
    if let Some(Value::Array(children)) = node.get("children") {
        for c in children {
            descendants(c, out);
        }
    }
}

fn in_use(nodes: &[&Value], swap_devs: &[&str]) -> Option<InUse> {
    let mounts: Vec<&str> = nodes.iter().flat_map(|n| mountpoints(n)).collect();
    let is_medium = nodes.iter().any(|n| as_str(n.get("fstype")) == Some("iso9660"))
        || mounts.iter().any(|m| m.starts_with("/run/archiso"));
    if is_medium {
        return Some(InUse::InstallMedium);
    }
    if let Some(m) = mounts.iter().find(|m| **m != "[SWAP]") {
        return Some(InUse::Mounted((*m).to_string()));
    }
    let swapping = mounts.contains(&"[SWAP]")
        || nodes.iter().any(|n| as_str(n.get("path")).is_some_and(|p| swap_devs.contains(&p)));
    if swapping {
        return Some(InUse::Swap);
    }
    nodes.iter().find_map(|n| {
        let ty = as_str(n.get("type"))?;
        (matches!(ty, "crypt" | "lvm" | "dm" | "mpath") || ty.starts_with("raid"))
            .then(|| InUse::OpenVolume(ty.to_string()))
    })
}

pub fn parse(lsblk_json: &str, links: &[(PathBuf, PathBuf)], swaps: &str) -> Result<Vec<Disk>, String> {
    let root: Value = serde_json::from_str(lsblk_json).map_err(|e| format!("invalid lsblk output: {e}"))?;
    let devices = root.get("blockdevices").and_then(Value::as_array).ok_or("lsblk output has no blockdevices")?;
    // /proc/swaps: a header line, then "<device> <type> <size> <used> <priority>".
    let swap_devs: Vec<&str> = swaps.lines().skip(1).filter_map(|l| l.split_whitespace().next()).collect();

    let mut disks = Vec::new();
    for node in devices {
        let name = as_str(node.get("name")).unwrap_or("");
        if as_str(node.get("type")) != Some("disk") || name.starts_with("zram") || name.starts_with("ram") {
            continue;
        }
        let dev = PathBuf::from(as_str(node.get("path")).map_or_else(|| format!("/dev/{name}"), str::to_string));
        let mut nodes = Vec::new();
        descendants(node, &mut nodes);
        let contents: Vec<String> = nodes
            .iter()
            .filter_map(|n| as_str(n.get("fstype")))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_string)
            .collect();
        let size_bytes = as_u64(node.get("size"));
        let id = stable_id(links, &dev);
        let availability = if size_bytes < MIN_DISK_BYTES {
            Availability::Excluded(Excluded::TooSmall)
        } else if as_bool(node.get("ro")) {
            Availability::Excluded(Excluded::ReadOnly)
        } else if id.is_none() {
            Availability::Excluded(Excluded::NoStableId)
        } else {
            in_use(&nodes, &swap_devs).map_or(Availability::Available, Availability::InUse)
        };
        disks.push(Disk {
            id: id.unwrap_or_else(|| DiskId(dev.to_string_lossy().into_owned())),
            model: as_str(node.get("model")).unwrap_or("").trim().to_string(),
            transport: as_str(node.get("tran")).unwrap_or("").to_string(),
            dev,
            size_bytes,
            contents,
            availability,
        });
    }
    Ok(disks)
}

/// Lexically resolves `target` against `base` (a directory), dropping `.` and applying `..`.
pub fn resolve(base: &Path, target: &Path) -> PathBuf {
    let mut out = if target.is_absolute() { PathBuf::from("/") } else { base.to_path_buf() };
    for c in target.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(n) => out.push(n),
            _ => {}
        }
    }
    out
}

/// `(link, resolved target)` for every symlink in `{root}/dev/disk/{dir}`, both expressed without `root`.
fn read_links(root: &Path, dir: &str) -> Vec<(PathBuf, PathBuf)> {
    let rel = Path::new("/dev/disk").join(dir);
    let Ok(entries) = std::fs::read_dir(root.join("dev/disk").join(dir)) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let target = std::fs::read_link(e.path()).ok()?;
            Some((rel.join(e.file_name()), resolve(&rel, &target)))
        })
        .collect()
}

pub fn collect(runner: &dyn Runner, root: &Path) -> Result<Vec<Disk>, String> {
    let json = runner.output("lsblk", &LSBLK_ARGS).map_err(|e| format!("lsblk: {e}"))?;
    let mut links = read_links(root, "by-id");
    links.extend(read_links(root, "by-path"));
    let swaps = std::fs::read_to_string(root.join("proc/swaps")).unwrap_or_default();
    parse(&json, &links, &swaps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn l(link: &str, target: &str) -> (PathBuf, PathBuf) {
        (PathBuf::from(link), PathBuf::from(target))
    }

    fn id(s: &str) -> Option<DiskId> {
        Some(DiskId(s.to_string()))
    }

    #[test]
    fn stable_id_prefers_by_id_prefix_then_smallest() {
        let links = [
            l("/dev/disk/by-path/pci-0000:01:00.0-nvme-1", "/dev/nvme0n1"),
            l("/dev/disk/by-id/nvme-eui.0025385b21400123", "/dev/nvme0n1"),
            l("/dev/disk/by-id/nvme-Samsung_SSD_990_PRO_2TB_X", "/dev/nvme0n1"),
            l("/dev/disk/by-id/nvme-Samsung_SSD_990_PRO_2TB_X-part1", "/dev/nvme0n1p1"),
        ];
        assert_eq!(stable_id(&links, Path::new("/dev/nvme0n1")), id("/dev/disk/by-id/nvme-Samsung_SSD_990_PRO_2TB_X"));
    }

    #[test]
    fn stable_id_prefers_known_prefix_over_other_by_id_over_by_path() {
        let links = [
            l("/dev/disk/by-id/wwn-0x5000", "/dev/sda"),
            l("/dev/disk/by-id/ata-WDC_X", "/dev/sda"),
            l("/dev/disk/by-path/pci-0-ata-1", "/dev/sda"),
        ];
        assert_eq!(stable_id(&links, Path::new("/dev/sda")), id("/dev/disk/by-id/ata-WDC_X"));
        assert_eq!(stable_id(&links[..1], Path::new("/dev/sda")), id("/dev/disk/by-id/wwn-0x5000"));
        assert_eq!(stable_id(&links[2..], Path::new("/dev/sda")), id("/dev/disk/by-path/pci-0-ata-1"));
    }

    #[test]
    fn stable_id_ignores_partitions_and_other_devices() {
        let links = [
            l("/dev/disk/by-id/ata-X-part1", "/dev/sda"),
            l("/dev/disk/by-path/pci-0-ata-1-part2", "/dev/sda"),
            l("/dev/disk/by-id/ata-Y", "/dev/sdb"),
        ];
        assert_eq!(stable_id(&links, Path::new("/dev/sda")), None);
    }

    fn links_for(devs: &[(&str, &str)]) -> Vec<(PathBuf, PathBuf)> {
        devs.iter().map(|(link, dev)| l(link, dev)).collect()
    }

    fn by_dev<'a>(disks: &'a [Disk], dev: &str) -> &'a Disk {
        disks.iter().find(|d| d.dev == Path::new(dev)).unwrap_or_else(|| panic!("no disk {dev}"))
    }

    #[test]
    fn fixture_two_disks_and_usb() {
        let links = links_for(&[
            ("/dev/disk/by-id/nvme-Samsung_SSD_980_PRO_2TB_S69ENX0T", "/dev/nvme0n1"),
            ("/dev/disk/by-id/ata-WDC_WD40EFRX-68N32N0_WD-WCC7K1", "/dev/sda"),
            ("/dev/disk/by-id/usb-Ultra_USB_3.0_0401-0:0", "/dev/sdb"),
        ]);
        let disks = parse(include_str!("../../tests/fixtures/lsblk-two-disks-usb.json"), &links, "").unwrap();
        assert_eq!(disks.len(), 3);
        let nvme = by_dev(&disks, "/dev/nvme0n1");
        assert_eq!(nvme.availability, Availability::Available);
        assert_eq!(nvme.contents, ["ntfs", "vfat"]);
        assert_eq!(nvme.model, "Samsung SSD 980 PRO 2TB");
        assert_eq!(nvme.transport, "nvme");
        assert_eq!(nvme.size_bytes, 2000398934016);
        let sata = by_dev(&disks, "/dev/sda");
        assert_eq!(sata.availability, Availability::Available);
        assert!(sata.contents.is_empty());
        assert_eq!(by_dev(&disks, "/dev/sdb").availability, Availability::InUse(InUse::InstallMedium));
    }

    #[test]
    fn stable_id_only_rejects_part_digits_suffix() {
        let links = [
            l("/dev/disk/by-id/usb-SanDisk_Cruzer-part-0:0", "/dev/sda"),
            l("/dev/disk/by-id/ata-X-part12", "/dev/sdb"),
            l("/dev/disk/by-id/ata-Z-part", "/dev/sdc"),
        ];
        assert_eq!(stable_id(&links, Path::new("/dev/sda")), id("/dev/disk/by-id/usb-SanDisk_Cruzer-part-0:0"));
        assert_eq!(stable_id(&links, Path::new("/dev/sdb")), None);
        assert_eq!(stable_id(&links, Path::new("/dev/sdc")), id("/dev/disk/by-id/ata-Z-part"));
    }

    fn one_disk(child: &str) -> Availability {
        let json = format!(
            r#"{{"blockdevices":[{{"name":"sda","path":"/dev/sda","type":"disk","size":1000204886016,"ro":false,
            "children":[{child}]}}]}}"#
        );
        let links = links_for(&[("/dev/disk/by-id/ata-X", "/dev/sda")]);
        parse(&json, &links, "").unwrap().remove(0).availability
    }

    #[test]
    fn in_use_swap_mountpoint() {
        let part = r#"{"name":"sda1","path":"/dev/sda1","type":"part","fstype":"swap","mountpoints":["[SWAP]"]}"#;
        assert_eq!(one_disk(part), Availability::InUse(InUse::Swap));
    }

    #[test]
    fn in_use_open_volumes() {
        for ty in ["lvm", "raid1", "dm"] {
            let part = format!(
                r#"{{"name":"sda1","path":"/dev/sda1","type":"part","mountpoints":[null],
                "children":[{{"name":"v","path":"/dev/mapper/v","type":"{ty}","mountpoints":[null]}}]}}"#
            );
            assert_eq!(one_disk(&part), Availability::InUse(InUse::OpenVolume(ty.into())), "{ty}");
        }
    }

    #[test]
    fn in_use_install_medium_by_mountpoint_without_iso9660() {
        let part = r#"{"name":"sda1","path":"/dev/sda1","type":"part","fstype":"vfat",
            "mountpoints":["/run/archiso/bootmnt"]}"#;
        assert_eq!(one_disk(part), Availability::InUse(InUse::InstallMedium));
    }

    #[test]
    fn fixture_in_use() {
        let links = links_for(&[
            ("/dev/disk/by-id/nvme-WD_BLACK_SN850X_1000GB_A", "/dev/nvme0n1"),
            ("/dev/disk/by-id/ata-CT500MX500SSD1_B", "/dev/sda"),
            ("/dev/disk/by-id/virtio-vda0", "/dev/vda"),
        ]);
        let swaps = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n/dev/sda1 partition 8388604 0 -2\n";
        let disks = parse(include_str!("../../tests/fixtures/lsblk-in-use.json"), &links, swaps).unwrap();
        assert_eq!(by_dev(&disks, "/dev/nvme0n1").availability, Availability::InUse(InUse::Mounted("/".into())));
        assert_eq!(by_dev(&disks, "/dev/sda").availability, Availability::InUse(InUse::Swap));
        assert_eq!(by_dev(&disks, "/dev/vda").availability, Availability::InUse(InUse::OpenVolume("crypt".into())));
    }

    #[test]
    fn fixture_small_readonly_and_no_link() {
        let links = links_for(&[
            ("/dev/disk/by-id/ata-QEMU_HARDDISK_1", "/dev/sda"),
            ("/dev/disk/by-id/ata-Samsung_SSD_860_2", "/dev/sdb"),
        ]);
        let disks = parse(include_str!("../../tests/fixtures/lsblk-small-and-ro.json"), &links, "").unwrap();
        assert_eq!(by_dev(&disks, "/dev/sda").availability, Availability::Excluded(Excluded::TooSmall));
        assert_eq!(by_dev(&disks, "/dev/sdb").availability, Availability::Excluded(Excluded::ReadOnly));
        assert_eq!(by_dev(&disks, "/dev/sdc").availability, Availability::Excluded(Excluded::NoStableId));
    }

    #[test]
    fn excluded_wins_over_in_use() {
        // sda is small AND has a swap partition; the nvme in lsblk-in-use is mounted but has no link.
        let links = links_for(&[("/dev/disk/by-id/ata-small", "/dev/sda")]);
        let json = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","size":1073741824,"ro":false,
            "tran":"sata","model":"Tiny","fstype":null,"mountpoints":[null],
            "children":[{"name":"sda1","path":"/dev/sda1","type":"part","size":1,"ro":false,"fstype":"ext4","mountpoints":["/"]}]}]}"#;
        let disks = parse(json, &links, "").unwrap();
        assert_eq!(disks[0].availability, Availability::Excluded(Excluded::TooSmall));
        let nolink = parse(json, &[], "").unwrap();
        assert_eq!(nolink[0].availability, Availability::Excluded(Excluded::TooSmall));
    }

    #[test]
    fn no_link_beats_in_use() {
        let json = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","size":100000000000,"ro":false,
            "tran":"sata","model":"Big","fstype":null,"mountpoints":[null],
            "children":[{"name":"sda1","path":"/dev/sda1","type":"part","size":1,"ro":false,"fstype":"ext4","mountpoints":["/"]}]}]}"#;
        assert_eq!(parse(json, &[], "").unwrap()[0].availability, Availability::Excluded(Excluded::NoStableId));
    }

    #[test]
    fn legacy_lsblk_formats_parse() {
        // Older util-linux prints ro as "0"/"1" and a single "mountpoint".
        let links = links_for(&[("/dev/disk/by-id/ata-A", "/dev/sda")]);
        let json = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","size":"100000000000","ro":"1",
            "tran":"sata","model":"Old","fstype":null,"mountpoint":null}]}"#;
        let disks = parse(json, &links, "").unwrap();
        assert_eq!(disks[0].availability, Availability::Excluded(Excluded::ReadOnly));
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(parse("not json", &[], "").is_err());
    }

    struct Fake(String);
    impl Runner for Fake {
        fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
            assert_eq!(program, "lsblk");
            assert_eq!(args, LSBLK_ARGS);
            Ok(self.0.clone())
        }
        fn online(&self) -> bool {
            false
        }
    }

    #[test]
    fn collect_reads_links_and_swaps_under_root() {
        let root = tempfile::tempdir().unwrap();
        let by_id = root.path().join("dev/disk/by-id");
        std::fs::create_dir_all(&by_id).unwrap();
        std::fs::create_dir_all(root.path().join("dev/disk/by-path")).unwrap();
        std::fs::create_dir_all(root.path().join("proc")).unwrap();
        std::os::unix::fs::symlink("../../sda", by_id.join("ata-A")).unwrap();
        std::os::unix::fs::symlink("../../sda1", by_id.join("ata-A-part1")).unwrap();
        std::fs::write(root.path().join("proc/swaps"), "Filename Type Size Used Priority\n").unwrap();
        let json = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","size":100000000000,"ro":false,
            "tran":"sata","model":"Disk","fstype":null,"mountpoints":[null]}]}"#;
        let disks = collect(&Fake(json.into()), root.path()).unwrap();
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].id, DiskId("/dev/disk/by-id/ata-A".into()));
        assert_eq!(disks[0].availability, Availability::Available);
    }
}
