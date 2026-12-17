//! NVIDIA detection from `lspci -nn`: which cards the open kernel modules support, and what to install for them.

use crate::plan::Distro;
use std::io;
use std::sync::LazyLock;

/// PCI classes of display devices: VGA, 3D and "other display" controllers (audio functions are not among them).
const DISPLAY_CLASSES: [u16; 3] = [0x0300, 0x0302, 0x0380];
const NVIDIA: u16 = 0x10de;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PciGpu {
    pub class: u16,
    pub vendor: u16,
    pub device: u16,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvidiaStatus {
    /// `lspci` worked and found no NVIDIA display device.
    Absent,
    /// Turing or newer: the open kernel modules work. Holds the display name.
    Supported(String),
    /// An NVIDIA card older than Turing: no driver is installed. Holds the display name.
    PreTuring(String),
    /// `lspci` failed, so nothing is known. Holds the reason.
    Unknown(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvidiaSetup {
    None,
    ArchOpen,
    CachyosChwd,
}

/// Device ids supported by NVIDIA's open modules, sorted; parsed once.
pub static NVIDIA_OPEN_IDS: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let mut ids: Vec<u16> = include_str!("../../data/nvidia-open-ids.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| u16::from_str_radix(l, 16).ok())
        .collect();
    ids.sort_unstable();
    ids
});

/// In the table, or newer than everything in it (newer chips get higher ids).
pub fn turing_plus(device: u16) -> bool {
    let ids = &*NVIDIA_OPEN_IDS;
    ids.binary_search(&device).is_ok() || ids.last().is_some_and(|max| device > *max)
}

fn hex4(s: &str) -> Option<u16> {
    (s.len() == 4).then(|| u16::from_str_radix(s, 16).ok()).flatten()
}

/// One `lspci -nn` line: `01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GA104 [GeForce RTX 3070] [10de:2484] (rev a1)`.
fn parse_line(line: &str) -> Option<PciGpu> {
    let (head, rest) = line.split_once("]: ")?;
    let class = hex4(head.rsplit_once('[')?.1)?;
    if !DISPLAY_CLASSES.contains(&class) {
        return None;
    }
    // The ids are the last `[vvvv:dddd]`; a trailing `(rev xx)` may follow.
    let open = rest.rfind(" [").filter(|&i| rest[i + 2..].split_once(']').is_some_and(|(id, _)| is_ids(id)))?;
    let (vendor, device) = rest[open + 2..].split_once(']')?.0.split_once(':')?;
    Some(PciGpu { class, vendor: hex4(vendor)?, device: hex4(device)?, name: rest[..open].trim().to_string() })
}

fn is_ids(s: &str) -> bool {
    s.split_once(':').is_some_and(|(v, d)| hex4(v).is_some() && hex4(d).is_some())
}

/// The display devices (classes 0300, 0302, 0380) in `lspci -nn` output.
pub fn parse_lspci_nn(text: &str) -> Vec<PciGpu> {
    text.lines().filter_map(parse_line).collect()
}

/// `"NVIDIA " + ` the last `[...]` of the name, or the name itself when it has none.
fn display_name(name: &str) -> String {
    let short = name.rfind('[').and_then(|i| name[i + 1..].strip_suffix(']')).unwrap_or(name);
    format!("NVIDIA {}", short.trim())
}

pub fn nvidia_status(lspci_nn: io::Result<String>) -> NvidiaStatus {
    let text = match lspci_nn {
        Ok(t) => t,
        Err(e) => return NvidiaStatus::Unknown(e.to_string()),
    };
    let nvidia: Vec<PciGpu> = parse_lspci_nn(&text).into_iter().filter(|g| g.vendor == NVIDIA).collect();
    if let Some(g) = nvidia.iter().find(|g| turing_plus(g.device)) {
        NvidiaStatus::Supported(display_name(&g.name))
    } else if let Some(g) = nvidia.first() {
        NvidiaStatus::PreTuring(display_name(&g.name))
    } else {
        NvidiaStatus::Absent
    }
}

pub fn nvidia_setup(distro: Distro, status: &NvidiaStatus) -> NvidiaSetup {
    match (status, distro) {
        (NvidiaStatus::Supported(_), Distro::Arch) => NvidiaSetup::ArchOpen,
        (NvidiaStatus::Supported(_), Distro::Cachyos) => NvidiaSetup::CachyosChwd,
        _ => NvidiaSetup::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURING: &str = include_str!("../../tests/fixtures/lspci-nn-turing.txt");
    const PASCAL: &str = include_str!("../../tests/fixtures/lspci-nn-pascal.txt");
    const HYBRID: &str = include_str!("../../tests/fixtures/lspci-nn-hybrid.txt");
    const AMD: &str = include_str!("../../tests/fixtures/lspci-nn-amd.txt");

    fn status(text: &str) -> NvidiaStatus {
        nvidia_status(Ok(text.to_string()))
    }

    #[test]
    fn table_has_turing_and_later_only() {
        let ids = &*NVIDIA_OPEN_IDS;
        assert!(ids.len() >= 250);
        assert!(ids.iter().all(|&i| i >= 0x1E00));
        for id in [0x1E04, 0x1F82, 0x2182, 0x2484, 0x25A2, 0x2684] {
            assert!(ids.contains(&id), "{id:04X}");
        }
        assert!(!ids.contains(&0x1B80) && !ids.contains(&0x1C82));
        assert!(turing_plus(0x3F00));
        assert!(!turing_plus(0x1B80));
    }

    #[test]
    fn parse_keeps_only_display_functions() {
        let gpus = parse_lspci_nn(TURING);
        assert_eq!(gpus.len(), 1);
        assert_eq!((gpus[0].vendor, gpus[0].device, gpus[0].class), (0x10de, 0x2484, 0x0300));
        assert_eq!(gpus[0].name, "NVIDIA Corporation GA104 [GeForce RTX 3070]");
        let hybrid = parse_lspci_nn(HYBRID);
        assert_eq!(hybrid.iter().map(|g| g.class).collect::<Vec<_>>(), [0x0300, 0x0302]);
    }

    #[test]
    fn status_per_fixture() {
        assert_eq!(status(TURING), NvidiaStatus::Supported("NVIDIA GeForce RTX 3070".into()));
        assert_eq!(status(PASCAL), NvidiaStatus::PreTuring("NVIDIA GeForce GTX 1080".into()));
        assert_eq!(status(HYBRID), NvidiaStatus::Supported("NVIDIA GeForce RTX 3050 Mobile".into()));
        assert_eq!(status(AMD), NvidiaStatus::Absent);
    }

    #[test]
    fn newer_than_the_table_is_supported() {
        let line = "01:00.0 VGA compatible controller [0300]: NVIDIA Corporation GB999 [GeForce RTX 9090] [10de:3f00] (rev a1)\n";
        assert_eq!(status(line), NvidiaStatus::Supported("NVIDIA GeForce RTX 9090".into()));
    }

    #[test]
    fn failing_lspci_is_unknown_not_absent() {
        let s = nvidia_status(Err(io::Error::other("lspci: not found")));
        assert!(matches!(s, NvidiaStatus::Unknown(ref why) if why.contains("lspci")));
    }

    #[test]
    fn setup_follows_distro_only_when_supported() {
        let ok = NvidiaStatus::Supported("x".into());
        assert_eq!(nvidia_setup(Distro::Arch, &ok), NvidiaSetup::ArchOpen);
        assert_eq!(nvidia_setup(Distro::Cachyos, &ok), NvidiaSetup::CachyosChwd);
        for s in [NvidiaStatus::PreTuring("x".into()), NvidiaStatus::Unknown("x".into()), NvidiaStatus::Absent] {
            assert_eq!(nvidia_setup(Distro::Arch, &s), NvidiaSetup::None);
        }
    }
}
