mod common;

use common::FakeRunner;
use flux_iso::probe::gpu::NvidiaStatus;
use flux_iso::probe::{
    self,
    system::{CpuLevel, CpuVendor},
};
use std::collections::HashMap;
use std::path::Path;

#[test]
fn collects_inventory_from_fixtures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let root = dir.join("root");
    let lsblk = format!("lsblk {}", probe::disks::LSBLK_ARGS.join(" "));
    let outputs = HashMap::from([
        (lsblk, include_str!("fixtures/lsblk-two-disks-usb.json").to_string()),
        (
            format!("{}/lib/ld-linux-x86-64.so.2 --help", root.display()),
            include_str!("fixtures/ldso-v3.txt").to_string(),
        ),
        ("lspci -mm".to_string(), include_str!("fixtures/lspci-mm.txt").to_string()),
        ("lspci -nn".to_string(), include_str!("fixtures/lspci-nn-hybrid.txt").to_string()),
    ]);
    let runner = FakeRunner { outputs, online: true };
    let inv = probe::collect(&root, &dir.join("flux"), &runner).unwrap();
    assert_eq!(inv.disks.len(), 3);
    assert!(inv.uefi);
    assert_eq!(inv.cpu_level, CpuLevel::V3);
    assert!(inv.mem_bytes > 0);
    assert!(inv.online);
    assert_eq!(inv.gpus.len(), 2);
    assert_eq!(inv.nvidia, NvidiaStatus::Supported("NVIDIA GeForce RTX 3050 Mobile".into()));
    assert_eq!(inv.cpu_vendor, CpuVendor::Amd);
    assert_eq!(inv.keymaps, ["es", "la-latin1", "us"]);
    assert_eq!(inv.apps.categories.len(), 6);
}

/// Copies `src` to `dst`, keeping symlinks and skipping `skip` (a path relative to `src`).
fn copy_tree(src: &Path, dst: &Path, skip: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let (from, to) = (e.path(), dst.join(e.file_name()));
        if from.ends_with(skip) {
            continue;
        }
        let ty = e.file_type().unwrap();
        if ty.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from).unwrap(), &to).unwrap();
        } else if ty.is_dir() {
            copy_tree(&from, &to, skip);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

fn lsblk_only() -> HashMap<String, String> {
    let lsblk = format!("lsblk {}", probe::disks::LSBLK_ARGS.join(" "));
    HashMap::from([(lsblk, include_str!("fixtures/lsblk-two-disks-usb.json").to_string())])
}

#[test]
fn bios_and_offline() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();
    copy_tree(&dir.join("root"), tmp.path(), Path::new("sys/firmware/efi"));
    assert!(!tmp.path().join("sys/firmware/efi").exists());
    let runner = FakeRunner { outputs: lsblk_only(), online: false };
    let inv = probe::collect(tmp.path(), &dir.join("flux"), &runner).unwrap();
    assert!(!inv.uefi);
    assert!(!inv.online);
    assert_eq!(inv.disks.len(), 3);
}

#[test]
fn missing_ldso_and_lspci_degrade() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let runner = FakeRunner { outputs: lsblk_only(), online: true };
    let inv = probe::collect(&dir.join("root"), &dir.join("flux"), &runner).unwrap();
    assert_eq!(inv.cpu_level, CpuLevel::X86_64);
    assert!(inv.gpus.is_empty());
    // lspci failing is "could not check", not "no NVIDIA card".
    assert!(matches!(inv.nvidia, NvidiaStatus::Unknown(_)));
}
