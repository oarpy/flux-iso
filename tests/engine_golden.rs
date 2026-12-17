//! Reference transcripts: everything the installer would run for four example plans.
mod common;

use flux_iso::engine::{Ctx, Facts, Secrets, simulate};
use flux_iso::plan::{Bootloader, Compositor, DiskId, Distro, Filesystem, Plan, SecretsInput};
use flux_iso::probe::gpu::NvidiaSetup;
use flux_iso::probe::system::{CpuLevel, CpuVendor};
use std::collections::HashMap;
use std::path::Path;

const SYS: &str = "/dev/disk/by-id/nvme-Samsung_SSD_980_PRO_2TB_S69ENX0T";
const HOME: &str = "/dev/disk/by-id/ata-WDC_WD40EFRX-68N32N0_WD-WCC7K1";
const IW_DEV: &str = include_str!("fixtures/iw-dev.txt");

#[allow(clippy::too_many_arguments)]
fn plan(
    distro: Distro,
    locale: &str,
    keymap: &str,
    timezone: &str,
    home: bool,
    root_size_gib: Option<u64>,
    filesystem: Filesystem,
    encrypt: bool,
    bootloader: Bootloader,
    compositor: Compositor,
    optional_pkgs: &[&str],
) -> Plan {
    Plan {
        version: 1,
        distro,
        locale: locale.into(),
        keymap: keymap.into(),
        timezone: timezone.into(),
        system_disk: DiskId(SYS.into()),
        home_disk: home.then(|| DiskId(HOME.into())),
        root_size_gib,
        filesystem,
        encrypt,
        bootloader,
        hostname: "flux-pc".into(),
        username: "adrao".into(),
        compositor,
        optional_pkgs: optional_pkgs.iter().map(|s| s.to_string()).collect(),
    }
}

fn run_plan(plan: Plan, level: CpuLevel, vendor: CpuVendor, nvidia: NvidiaSetup, iw: Option<&str>) -> String {
    let mut inv = common::fixture_inventory();
    let template = inv.disks[0].clone();
    let mut ids = vec![plan.system_disk.clone()];
    ids.extend(plan.home_disk.clone());
    inv.disks = ids.into_iter().map(|id| flux_iso::probe::disks::Disk { id, ..template.clone() }).collect();
    inv.locales.push(plan.locale.clone());
    inv.keymaps.push(plan.keymap.clone());
    inv.timezones.push(plan.timezone.clone());
    let facts = Facts { root: true, live_iso: true, uefi: true, online: true, path: String::new() };
    let mut ctx =
        Ctx::new(plan.clone(), &inv, "/usr/share/flux-iso/flux".into(), "/usr/share/flux-iso/firstboot".into(), facts);
    ctx.cpu_level = level;
    ctx.cpu_vendor = vendor;
    ctx.nvidia = nvidia;
    let input = SecretsInput {
        password: "hunter2-secret".into(),
        password_again: "hunter2-secret".into(),
        passphrase: "luks-passphrase-1".into(),
        passphrase_again: "luks-passphrase-1".into(),
    };
    let secrets = Secrets::from_input(&plan, &input);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/root");
    let outputs: HashMap<String, String> = iw.map(|s| ("iw dev".to_string(), s.to_string())).into_iter().collect();
    let (res, transcript) = simulate(&ctx, &secrets, &root, outputs);
    assert!(res.is_ok(), "{res:?}\n{transcript}");
    transcript
}

fn arch() -> String {
    run_plan(
        plan(
            Distro::Arch,
            "en_US.UTF-8",
            "us",
            "UTC",
            false,
            None,
            Filesystem::Ext4,
            false,
            Bootloader::SystemdBoot,
            Compositor::Sway,
            &[],
        ),
        CpuLevel::V3,
        CpuVendor::Intel,
        NvidiaSetup::None,
        None,
    )
}

fn cachyos_luks() -> String {
    run_plan(
        plan(
            Distro::Cachyos,
            "es_AR.UTF-8",
            "la-latin1",
            "America/Argentina/Buenos_Aires",
            true,
            None,
            Filesystem::Btrfs,
            true,
            Bootloader::Grub,
            Compositor::Hyprland,
            &["zen-browser-bin", "glab"],
        ),
        CpuLevel::V3,
        CpuVendor::Amd,
        NvidiaSetup::CachyosChwd,
        Some(IW_DEV),
    )
}

fn cachyos_v4_transcript() -> String {
    run_plan(
        plan(
            Distro::Cachyos,
            "en_US.UTF-8",
            "us",
            "UTC",
            false,
            None,
            Filesystem::Btrfs,
            false,
            Bootloader::SystemdBoot,
            Compositor::Niri,
            &[],
        ),
        CpuLevel::V4,
        CpuVendor::Intel,
        NvidiaSetup::None,
        None,
    )
}

fn arch_root_size() -> String {
    run_plan(
        plan(
            Distro::Arch,
            "en_US.UTF-8",
            "us",
            "UTC",
            false,
            Some(100),
            Filesystem::Btrfs,
            false,
            Bootloader::SystemdBoot,
            Compositor::Hyprland,
            &[],
        ),
        CpuLevel::V3,
        CpuVendor::Amd,
        NvidiaSetup::ArchOpen,
        None,
    )
}

#[test]
fn arch_ext4_plain_systemd_boot() {
    insta::assert_snapshot!(arch());
}

#[test]
fn cachyos_btrfs_luks_grub_home() {
    insta::assert_snapshot!(cachyos_luks());
}

#[test]
fn cachyos_v4() {
    insta::assert_snapshot!(cachyos_v4_transcript());
}

#[test]
fn arch_root_size_nvidia() {
    insta::assert_snapshot!(arch_root_size());
}

fn all() -> Vec<String> {
    vec![arch(), cachyos_luks(), cachyos_v4_transcript(), arch_root_size()]
}

#[test]
fn no_secret_in_any_transcript() {
    for t in all() {
        for s in ["hunter2-secret", "luks-passphrase-1", "correct horse battery"] {
            assert!(!t.contains(s), "secret {s} leaked:\n{t}");
        }
        assert!(t.contains("<oculta>"));
    }
}

#[test]
fn steps_run_in_order() {
    for t in all() {
        let at = |needle: &str| t.find(needle).unwrap_or_else(|| panic!("missing {needle}\n{t}"));
        let rat = |needle: &str| t.rfind(needle).unwrap_or_else(|| panic!("missing {needle}\n{t}"));
        assert!(at("$ wipefs") > at("$ timedatectl set-ntp true"));
        assert!(at("pacstrap") > rat("$ mount"));
        let boot = t.find("bootctl").or_else(|| t.find("grub-install")).expect("no bootloader command");
        assert!(boot > at("useradd"));
        let last = t.lines().rev().find(|l| !l.trim().is_empty()).unwrap();
        assert!(last.starts_with("$ umount -R /mnt") || last.starts_with("$ cryptsetup close"), "last: {last}");
    }
}
