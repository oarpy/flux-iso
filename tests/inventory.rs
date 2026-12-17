mod common;

use common::FakeRunner;
use flux_iso::probe::{self, system::CpuLevel};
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
    ]);
    let runner = FakeRunner { outputs, online: true };
    let inv = probe::collect(&root, &dir.join("flux"), &runner).unwrap();
    assert_eq!(inv.disks.len(), 3);
    assert!(inv.uefi);
    assert_eq!(inv.cpu_level, CpuLevel::V3);
    assert!(inv.mem_bytes > 0);
    assert!(inv.online);
    assert_eq!(inv.gpus.len(), 2);
    assert_eq!(inv.keymaps, ["es", "la-latin1", "us"]);
    assert_eq!(inv.apps.categories.len(), 6);
}
