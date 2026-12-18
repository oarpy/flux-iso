mod common;

use common::fixture_inventory;
use common::keys::press;
use common::render::render_to_string;
use flux_iso::i18n::Lang;
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::{Bootloader, DiskId, Filesystem, StepId};
use flux_iso::probe::Inventory;
use flux_iso::probe::disks::{Availability, Disk, Excluded, InUse};
use flux_iso::ui::app::{App, Screen};
use std::path::PathBuf;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);
const TO_DISK: &str = "enter enter es_AR enter tab la-latin1 enter enter";
const NVME: &str = "Samsung SSD 980 PRO 2TB";
const SATA: &str = "WDC WD40EFRX-68N32N0";

fn at_disk(inv: Inventory, mode: Mode) -> App {
    let mut a = App::new(inv, mode, Lang::Es, None, None);
    press(&mut a, TO_DISK);
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    a
}

fn render(app: &mut App) -> String {
    render_to_string(|f| app.draw(f), 100, 30)
}

fn disk_id(inv: &Inventory, model: &str) -> DiskId {
    inv.disks.iter().find(|d| d.model == model).unwrap().id.clone()
}

fn extra_disk(model: &str, gib: u64, availability: Availability) -> Disk {
    Disk {
        id: DiskId(format!("/dev/disk/by-id/ata-{}", model.replace(' ', "_"))),
        dev: PathBuf::from("/dev/sdz"),
        model: model.to_string(),
        size_bytes: gib << 30,
        transport: "sata".into(),
        contents: vec!["ext4".into(), "crypto_LUKS".into()],
        availability,
    }
}

#[test]
fn disk_list_shows_every_disk_with_details() {
    let mut a = at_disk(fixture_inventory(), SIM);
    let out = render(&mut a);
    assert!(out.contains(NVME));
    assert!(out.contains("NVMe · 1.8 TiB · nvme-"));
    assert!(out.contains("Tiene: NTFS, FAT32"));
    assert!(out.contains(SATA));
    assert!(out.contains("SATA · 3.6 TiB · ata-"));
    assert!(out.contains("Vacío"));
    assert!(out.contains("En uso: es el USB de instalación"));
    assert!(out.contains("[en uso: solo simulación]"));
    insta::assert_snapshot!(out);
}

#[test]
fn in_use_disk_is_selectable_only_in_simulation() {
    let usb_only = |inv: &mut Inventory| inv.disks.retain(|d| d.model == "Ultra USB 3.0");
    let mut inv = fixture_inventory();
    usb_only(&mut inv);
    let mut sim = at_disk(inv.clone(), SIM);
    press(&mut sim, "enter");
    assert_eq!(sim.screen, Screen::DiskSpace);

    let mut real = at_disk(inv, Mode::Real);
    let out = render(&mut real);
    assert!(!out.contains("[en uso: solo simulación]"));
    assert!(out.contains("En uso: es el USB de instalación"));
    press(&mut real, "enter");
    assert_eq!(real.screen, Screen::Step(StepId::Disk));
    assert!(real.draft.system_disk.is_none());
    assert!(real.toast.is_some());
}

#[test]
fn no_eligible_disk_explains_each_one_and_blocks_enter() {
    let mut inv = fixture_inventory();
    inv.disks.clear();
    inv.disks.push(extra_disk("Tiny Stick", 8, Availability::Excluded(Excluded::TooSmall)));
    inv.disks.push(extra_disk("Locked Disk", 500, Availability::Excluded(Excluded::ReadOnly)));
    let mut a = at_disk(inv, Mode::Real);
    let out = render(&mut a);
    assert!(out.contains("Tiny Stick") && out.contains("Locked Disk"));
    assert!(out.contains("Muy chico: se necesitan 20 GiB como mínimo"));
    assert!(out.contains("Solo lectura"));
    assert!(out.contains("Ningún disco se puede elegir"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    assert!(a.toast.is_some());
}

#[test]
fn excluded_disks_go_to_the_bottom() {
    let mut inv = fixture_inventory();
    inv.disks.insert(0, extra_disk("Tiny Stick", 8, Availability::Excluded(Excluded::TooSmall)));
    inv.disks.push(extra_disk("Busy Disk", 500, Availability::InUse(InUse::Mounted("/mnt/x".into()))));
    let mut a = at_disk(inv, SIM);
    let out = render(&mut a);
    assert!(out.find("Tiny Stick").unwrap() > out.find("Busy Disk").unwrap());
    assert!(out.find("Tiny Stick").unwrap() > out.find("Ultra USB 3.0").unwrap());
    assert!(out.contains("En uso: montado en /mnt/x"));
    // Excluded disks never take the cursor.
    press(&mut a, "down down down down down");
    press(&mut a, "enter");
    assert_eq!(a.draft.system_disk, Some(disk_id(&a.inv, "Busy Disk")));
}

#[test]
fn friendly_filesystem_names() {
    let mut inv = fixture_inventory();
    let mut d = extra_disk("Odd One", 500, Availability::Available);
    d.contents = vec!["btrfs".into(), "crypto_LUKS".into(), "swap".into(), "xfs".into()];
    inv.disks = vec![d];
    let mut a = at_disk(inv, SIM);
    assert!(render(&mut a).contains("Tiene: Btrfs, LUKS, swap, XFS"));
}

#[test]
fn long_model_is_cut_and_the_rail_border_stays() {
    let mut inv = fixture_inventory();
    inv.disks[0].model = "X".repeat(70);
    let mut a = at_disk(inv, SIM);
    let out = render(&mut a);
    assert!(out.contains('…'));
    for (y, line) in out.lines().enumerate().skip(5).take(22) {
        assert_eq!(line.chars().nth(34), Some('│'), "row {y}: {line:?}");
        assert!(line.chars().count() <= 100);
    }
}

#[test]
fn choosing_the_nvme_offers_home_on_the_other_disk() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    assert_eq!(a.draft.system_disk, Some(disk_id(&a.inv, NVME)));
    let out = render(&mut a);
    assert!(out.contains(&format!("/home en {SATA}")));
    assert!(out.contains("Usar todo el espacio") && out.contains("Elegir tamaño de /"));
    assert!(a.draft.home_disk.is_none());
    insta::assert_snapshot!(out);
    press(&mut a, "down");
    assert!(a.draft.home_disk.is_none(), "moving never chooses");
    press(&mut a, "space");
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    press(&mut a, "up space");
    assert!(a.draft.home_disk.is_none());
    press(&mut a, "down space");
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    assert_eq!(a.draft.root_size_gib, None);
}

#[test]
fn single_disk_offers_only_sizes() {
    let mut inv = fixture_inventory();
    inv.disks.retain(|d| d.model == NVME);
    let mut a = at_disk(inv, SIM);
    press(&mut a, "enter");
    let out = render(&mut a);
    assert!(!out.contains("/home en"));
    assert!(out.contains("Usar todo el espacio"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.draft.home_disk.is_none());
}

#[test]
fn custom_root_size_is_checked() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down down right 19");
    let out = render(&mut a);
    assert!(out.contains("Mínimo 20 GiB"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "bs bs");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace, "empty size blocks Enter");
    press(&mut a, "999999");
    assert!(render(&mut a).contains("Máximo 1861 GiB para este disco"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "bs bs bs bs bs bs");
    press(&mut a, "50");
    insta::assert_snapshot!(render(&mut a));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.root_size_gib, Some(50));
    // Going back and choosing "all" clears it.
    press(&mut a, "esc enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "down down left enter");
    assert_eq!(a.draft.root_size_gib, None);
}

#[test]
fn a_home_disk_gets_its_own_size() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter");
    assert!(!render(&mut a).contains("Elegir tamaño de /home"), "no /home disk, no /home size");
    press(&mut a, "down space");
    let out = render(&mut a);
    assert!(out.contains(&format!("/ en {NVME}")) && out.contains(&format!("/home en {SATA}")), "{out}");
    assert!(out.contains("Elegir tamaño de /home"), "{out}");
    // Home disk rows, the size of /, then the size of /home.
    press(&mut a, "down down right 5");
    let out = render(&mut a);
    assert!(out.contains("Tamaño de /home") && out.contains("Mínimo 10 GiB"), "{out}");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace, "a /home under the minimum blocks Enter");
    press(&mut a, "999999");
    assert!(render(&mut a).contains("Máximo 3725 GiB para este disco"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "bs bs bs bs bs bs bs 500");
    let out = render(&mut a);
    assert!(out.contains("/home 500 GiB · libre"), "{out}");
    assert!(out.contains("/ 1.8 TiB · EFI 1 GiB"), "the system disk keeps its line: {out}");
    insta::assert_snapshot!(out);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    assert_eq!(a.draft.home_size_gib, Some(500));
    assert_eq!(a.draft.root_size_gib, None);
    // Coming back shows the size as it was chosen.
    press(&mut a, "esc enter");
    assert!(render(&mut a).contains("500"));
}

#[test]
fn root_and_home_sizes_are_set_together() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down space down right 100 down down right 800 enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.root_size_gib, Some(100));
    assert_eq!(a.draft.home_size_gib, Some(800));
}

#[test]
fn dropping_the_home_disk_drops_its_size() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down space down down right 500 enter");
    assert_eq!(a.draft.home_size_gib, Some(500));
    press(&mut a, "esc enter up space enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.draft.home_disk.is_none());
    assert_eq!(a.draft.home_size_gib, None);
}

#[test]
fn esc_goes_back_one_screen_at_a_time() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter esc");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
}

#[test]
fn choosing_the_home_disk_as_system_clears_home() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down space down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    press(&mut a, "down enter");
    assert_eq!(a.draft.system_disk, Some(disk_id(&a.inv, SATA)));
    assert!(a.draft.home_disk.is_none());
    assert_eq!(a.screen, Screen::DiskSpace);
}

fn at_storage() -> App {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    a
}

#[test]
fn storage_defaults_and_choices() {
    let mut a = at_storage();
    let out = render(&mut a);
    assert!(out.contains("Btrfs") && out.contains("ext4"));
    assert!(out.contains("systemd-boot") && out.contains("GRUB"));
    assert!(!out.contains("Passphrase"));
    insta::assert_snapshot!(out);
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs);
    assert!(!a.draft.encrypt);
    assert_eq!(a.draft.bootloader, Bootloader::SystemdBoot);
    press(&mut a, "down");
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs, "moving never chooses");
    press(&mut a, "up space");
    assert_eq!(a.draft.filesystem, Filesystem::Ext4);
    press(&mut a, "left");
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs);
    press(&mut a, "right");
    assert_eq!(a.draft.filesystem, Filesystem::Ext4);
    press(&mut a, "down left");
    assert!(a.draft.encrypt);
    press(&mut a, "right");
    assert!(!a.draft.encrypt);
    press(&mut a, "down right");
    assert_eq!(a.draft.bootloader, Bootloader::Grub);
    press(&mut a, "left");
    assert_eq!(a.draft.bootloader, Bootloader::SystemdBoot);
}

#[test]
fn passphrase_is_masked_checked_and_blocks_enter() {
    let mut a = at_storage();
    press(&mut a, "down left down abc");
    let out = render(&mut a);
    assert!(out.contains("Passphrase") && out.contains("Repetir"));
    assert!(out.contains("•••"));
    assert!(!out.contains("abc"));
    assert!(out.contains("✗ mínimo 8 caracteres"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.toast.is_some());
    press(&mut a, "bs bs bs correct space horse");
    press(&mut a, "down correct space hors");
    assert!(render(&mut a).contains("✗ no coinciden"));
    press(&mut a, "e");
    let out = render(&mut a);
    assert!(out.contains("✓ coinciden"));
    assert!(out.contains("recuperación"));
    insta::assert_snapshot!(out);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.secrets.passphrase, "correct horse");
    assert!(a.draft.encrypt);
}

#[test]
fn storage_without_encryption_never_blocks() {
    let mut a = at_storage();
    press(&mut a, "down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
}

#[test]
fn walking_down_to_the_bootloader_keeps_btrfs() {
    let mut a = at_storage();
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs);
    press(&mut a, "down down");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs);
    assert!(!a.draft.encrypt);
    // Turning encryption on and walking on keeps it too.
    let mut b = at_storage();
    press(&mut b, "down left down down");
    assert_eq!(b.draft.filesystem, Filesystem::Btrfs);
    assert!(b.draft.encrypt);
}

#[test]
fn passphrase_notes_are_readable_at_80x24() {
    let mut a = at_storage();
    press(&mut a, "down left down abcde");
    let out = render_to_string(|f| a.draw(f), 80, 24);
    assert!(out.contains("✗ mínimo 8 caracteres"), "{out}");
    assert!(out.contains("BOOTLOADER"));
    press(&mut a, "enter");
    assert_eq!(a.toast.as_deref(), Some("Passphrase: mínimo 8 caracteres"));
    press(&mut a, "bs bs bs bs bs correct space horse down correct space hors");
    let out = render_to_string(|f| a.draw(f), 80, 24);
    assert!(out.contains("✗ no coinciden"), "{out}");
    assert!(out.contains("BOOTLOADER"));
    press(&mut a, "enter");
    assert_eq!(a.toast.as_deref(), Some("Las passphrases no coinciden"));
    press(&mut a, "e");
    assert!(render_to_string(|f| a.draw(f), 80, 24).contains("✓ coinciden"));
}

#[test]
fn luks_reminder_and_bootloader_fit_with_both_notes() {
    let mut a = at_storage();
    press(&mut a, "down left down abc down abd");
    for (w, h) in [(80, 24), (100, 30)] {
        let out = render_to_string(|f| a.draw(f), w, h);
        // The reminder wraps inside the content column, so its lines depend on the size.
        let lines: &[&str] = if w == 80 {
            &["Se pide en cada arranque; si la perdés,", "no hay recuperación."]
        } else {
            &["Se pide en cada arranque; si la perdés, no hay", "recuperación."]
        };
        for line in lines {
            assert!(out.contains(line), "{w}x{h}\n{out}");
        }
        assert!(out.contains("GRUB"), "{w}x{h}\n{out}");
        assert!(out.contains("BOOTLOADER"), "{w}x{h}\n{out}");
    }
    insta::assert_snapshot!(render_to_string(|f| a.draw(f), 80, 24));
}

#[test]
fn walking_to_the_sizes_never_marks_a_home_disk() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down down");
    assert!(a.draft.home_disk.is_none());
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.draft.home_disk.is_none());
}

#[test]
fn esc_restores_the_home_disk_as_it_was_on_entry() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down space");
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    assert!(a.draft.home_disk.is_none());
    // A value chosen earlier comes back, not "none".
    press(&mut a, "enter down space down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    press(&mut a, "enter up space");
    assert!(a.draft.home_disk.is_none());
    press(&mut a, "esc");
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
}

#[test]
fn three_home_candidates_keep_the_focused_row_visible_at_80x24() {
    let mut inv = fixture_inventory();
    for m in ["Alpha One", "Beta Two", "Gamma Three"] {
        inv.disks.push(extra_disk(m, 500, Availability::Available));
    }
    inv.disks.retain(|d| d.model != SATA);
    let mut a = at_disk(inv, SIM);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    let at = |a: &mut App| render_to_string(|f| a.draw(f), 80, 24);
    assert!(at(&mut a).contains("No, todo en"));
    press(&mut a, "down down down");
    let out = at(&mut a);
    assert!(out.contains("Gamma Three"), "{out}");
    press(&mut a, "down");
    let out = at(&mut a);
    assert!(out.contains("Usar todo el espacio"), "{out}");
    assert!(out.contains("EFI 1 GiB"), "{out}");
    press(&mut a, "up up");
    assert!(at(&mut a).contains("Beta Two"));
}

#[test]
fn layout_line_says_what_happens_to_the_rest_of_the_disk() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter");
    let out = render(&mut a);
    assert!(out.contains("/ 1.8 TiB · EFI 1 GiB"), "{out}");
    press(&mut a, "down down right 200");
    let out = render(&mut a);
    assert!(out.contains("/ 200 GiB · libre 1.6 TiB · EFI 1 GiB"), "{out}");
    press(&mut a, "up space");
    let out = render(&mut a);
    assert!(out.contains("/home 3.6 TiB"), "{out}");
    // At 80x24 the screen scrolls to the focused size, with what is left of its disk.
    press(&mut a, "down");
    let narrow = render_to_string(|f| a.draw(f), 80, 24);
    assert!(narrow.contains("GiB") && !narrow.contains("G…"), "{narrow}");
    assert!(narrow.contains("libre 1.6 TiB") && narrow.contains("EFI 1 GiB"), "{narrow}");
    press(&mut a, "down down");
    let narrow = render_to_string(|f| a.draw(f), 80, 24);
    assert!(narrow.contains("/home 3.6 TiB"), "{narrow}");
}

#[test]
fn layout_line_in_english() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::En, None, None);
    press(&mut a, "enter enter en_US enter tab us enter enter");
    assert_eq!(a.screen, Screen::Step(StepId::Disk));
    press(&mut a, "enter down down right 200");
    assert!(render(&mut a).contains("/ 200 GiB · free 1.6 TiB · EFI 1 GiB"));
}

#[test]
fn storage_enter_advances_and_never_changes_a_choice() {
    let mut a = at_storage();
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.draft.filesystem, Filesystem::Btrfs);
    assert!(!a.draft.encrypt);
    assert_eq!(a.draft.bootloader, Bootloader::SystemdBoot);
    // From the encryption and bootloader rows too.
    let mut a = at_storage();
    press(&mut a, "down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert!(!a.draft.encrypt);
    let mut a = at_storage();
    press(&mut a, "down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.draft.bootloader, Bootloader::SystemdBoot);
}

#[test]
fn storage_space_chooses_on_the_focused_group() {
    let mut a = at_storage();
    press(&mut a, "space");
    assert_eq!(a.draft.filesystem, Filesystem::Ext4);
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    press(&mut a, "down space");
    assert!(a.draft.encrypt);
    press(&mut a, "space");
    assert!(!a.draft.encrypt);
}

#[test]
fn disk_space_enter_advances_from_a_home_row_without_choosing() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::DiskSpace);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.draft.home_disk.is_none());
    press(&mut a, "esc enter down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage), "Enter on a home row advances too");
    assert!(a.draft.home_disk.is_none());
}

#[test]
fn disk_space_space_chooses_a_home_disk() {
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter down space");
    assert_eq!(a.screen, Screen::DiskSpace);
    assert_eq!(a.draft.home_disk, Some(disk_id(&a.inv, SATA)));
}

#[test]
fn the_key_bar_names_the_choosing_key_at_80x24() {
    let mut a = at_storage();
    let out = render_to_string(|f| a.draw(f), 80, 24);
    assert!(out.contains("Espacio Elegir") && out.contains("Enter Siguiente") && out.contains("Esc Atrás"), "{out}");
    let mut a = at_disk(fixture_inventory(), SIM);
    press(&mut a, "enter");
    let out = render_to_string(|f| a.draw(f), 80, 24);
    assert!(out.contains("Espacio Elegir") && out.contains("Enter Siguiente") && out.contains("Esc Atrás"), "{out}");
}
