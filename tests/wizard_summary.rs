mod common;

use common::fixture_inventory;
use common::keys::press;
use common::render::render_to_string;
use flux_iso::i18n::Lang;
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::validate::validate_plan;
use flux_iso::plan::{Bootloader, DiskId, Distro, Filesystem, Plan, StepId};
use flux_iso::probe::Inventory;
use flux_iso::probe::gpu::NvidiaStatus;
use flux_iso::ui::app::{App, Outcome, Screen};
use flux_iso::ui::theme::{DANGER, Depth, Theme, WARN};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use std::path::PathBuf;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);
const NVME: &str = "Samsung SSD 980 PRO 2TB";
const SATA: &str = "WDC WD40EFRX-68N32N0";

const WALK: &str = "enter enter es_AR enter tab la-latin1 enter Buenos enter enter down space down enter \
    down left down correct space horse down correct space horse enter \
    bs bs bs bs flux-pc tab adrao tab hunter22 tab hunter22 enter";

fn walked(export_to: Option<PathBuf>) -> App {
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, export_to);
    a.theme = Theme::new(Depth::True);
    press(&mut a, WALK);
    assert_eq!(a.screen, Screen::Step(StepId::Summary), "walk should end on the summary");
    a
}

fn disk_id(inv: &Inventory, model: &str) -> DiskId {
    inv.disks.iter().find(|d| d.model == model).unwrap().id.clone()
}

fn plan(inv: &Inventory) -> Plan {
    Plan {
        version: 1,
        distro: Distro::Cachyos,
        locale: "es_AR.UTF-8".into(),
        keymap: "la-latin1".into(),
        timezone: "America/Argentina/Buenos_Aires".into(),
        system_disk: disk_id(inv, NVME),
        home_disk: Some(disk_id(inv, SATA)),
        root_size_gib: None,
        home_size_gib: None,
        filesystem: Filesystem::Btrfs,
        encrypt: false,
        bootloader: Bootloader::SystemdBoot,
        hostname: "flux-pc".into(),
        username: "adrao".into(),
    }
}

fn loaded(p: Plan, mode: Mode, export_to: Option<PathBuf>) -> App {
    let mut a = App::new(fixture_inventory(), mode, Lang::Es, Some(p), export_to);
    a.theme = Theme::new(Depth::True);
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    a
}

fn render(app: &mut App) -> String {
    render_to_string(|f| app.draw(f), 100, 30)
}

fn color_of(app: &mut App, needle: &str) -> Option<Color> {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buf = terminal.backend().buffer();
    for y in 0..30 {
        let row: String = (0..100).map(|x| buf[(x, y)].symbol().to_string()).collect();
        if let Some(at) = row.find(needle) {
            return Some(buf[(row[..at].chars().count() as u16, y)].fg);
        }
    }
    None
}

fn rgb(c: flux_iso::ui::theme::Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

#[test]
fn full_walk_ends_on_a_summary_with_one_row_per_step() {
    let mut a = walked(None);
    let out = render(&mut a);
    for needle in [
        "Revisá todo antes de instalar",
        "CachyOS",
        "es_AR.UTF-8 · teclado la-latin1",
        "America/Argentina/Buenos_Aires",
        "(se borra entero)",
        "/home",
        "btrfs · cifrado LUKS2 · systemd-boot",
        "adrao @ flux-pc",
        "Instalar",
        "Guardar plan",
        "Salir",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
    assert!(out.contains(NVME) && out.contains(SATA));
    // Flux's own installer asks for the compositor and the apps on first boot.
    assert!(!out.contains("Compositor") && !out.contains("Apps"), "{out}");
    assert_eq!(color_of(&mut a, "(se borra entero)"), Some(rgb(DANGER)));
    insta::assert_snapshot!(out);
}

#[test]
fn enter_on_a_row_edits_that_step_and_comes_back() {
    let mut a = walked(None);
    press(&mut a, "down down down down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    assert!(a.return_to_summary);
    press(&mut a, "space enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert_eq!(a.draft.filesystem, Filesystem::Ext4);
    assert!(!a.return_to_summary);
    assert!(render(&mut a).contains("ext4 · cifrado LUKS2"));
}

#[test]
fn esc_on_a_step_opened_from_the_summary_returns_to_it() {
    let mut a = walked(None);
    press(&mut a, "down down down down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(!a.return_to_summary);
    // The first step too: Esc there would ask to quit on a normal walk.
    press(&mut a, "up up up up up enter");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
}

#[test]
fn a_normal_walk_never_leaves_the_flag_set() {
    let mut a = walked(None);
    assert!(!a.return_to_summary);
    press(&mut a, "enter");
    assert!(a.return_to_summary);
    press(&mut a, "tab");
    // Tab jumps to the summary from a step: the flag goes with it.
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(!a.return_to_summary);
}

#[test]
fn a_disk_missing_from_the_inventory_is_shown_and_blocks_install() {
    let inv = fixture_inventory();
    let mut p = plan(&inv);
    p.system_disk = DiskId("/dev/disk/by-id/ata-GONE".into());
    let mut a = loaded(p, SIM, None);
    let out = render(&mut a);
    assert!(out.contains("no se encontró") && out.contains("ata-GONE"), "{out}");
    assert_eq!(color_of(&mut a, "no se encontró"), Some(rgb(DANGER)));
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(a.toast.is_some());
}

#[test]
fn the_home_size_is_shown_and_checked_against_its_disk() {
    let inv = fixture_inventory();
    let mut p = plan(&inv);
    p.home_size_gib = Some(500);
    let mut a = loaded(p.clone(), SIM, None);
    a.secrets.password = "hunter22".into();
    a.secrets.password_again = "hunter22".into();
    assert!(render(&mut a).contains("/home 500 GiB"));
    // The SATA disk has 3.6 TiB.
    p.home_size_gib = Some(10_000);
    let mut a = loaded(p, SIM, None);
    a.secrets.password = "hunter22".into();
    a.secrets.password_again = "hunter22".into();
    let out = render(&mut a);
    assert!(out.contains("/home es más grande que su disco"), "{out}");
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
}

#[test]
fn a_loaded_plan_asks_for_passwords_before_install() {
    let inv = fixture_inventory();
    let mut a = loaded(plan(&inv), SIM, None);
    let out = render(&mut a);
    assert!(out.contains("contraseña: falta"), "{out}");
    assert_eq!(color_of(&mut a, "contraseña: falta"), Some(rgb(WARN)));
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    // Fill them through the User step: Enter on its row, then through the form.
    press(&mut a, "tab down down down down down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    press(&mut a, "tab tab hunter22 tab hunter22 enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(!render(&mut a).contains("contraseña: falta"));
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::ConfirmErase);
}

#[test]
fn install_stays_disabled_in_real_mode_when_the_loaded_disk_is_the_usb() {
    let inv = fixture_inventory();
    let mut p = plan(&inv);
    p.system_disk = disk_id(&inv, "Ultra USB 3.0");
    p.home_disk = None;
    assert!(!validate_plan(&p, &inv, &Mode::Real).is_empty());
    let mut a = loaded(p.clone(), Mode::Real, Some(PathBuf::from("/nonexistent/plan.json")));
    a.secrets.password = "hunter22".into();
    a.secrets.password_again = "hunter22".into();
    let out = render(&mut a);
    assert!(out.contains("USB de instalación"), "{out}");
    let outcome = press(&mut a, "tab enter");
    assert!(matches!(outcome, Outcome::Continue));
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(a.toast.is_some());
    // The same plan in simulation is allowed through.
    let mut sim = loaded(p, SIM, None);
    sim.secrets.password = "hunter22".into();
    sim.secrets.password_again = "hunter22".into();
    press(&mut sim, "tab enter");
    assert_eq!(sim.screen, Screen::ConfirmErase);
}

#[test]
fn confirm_needs_the_exact_word_and_esc_goes_back() {
    let mut a = walked(None);
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::ConfirmErase);
    let out = render(&mut a);
    assert!(out.contains("Confirmar borrado") && out.contains(NVME) && out.contains(SATA), "{out}");
    assert!(out.contains("BORRAR"));
    insta::assert_snapshot!(out);
    assert!(matches!(press(&mut a, "BORRA enter"), Outcome::Continue));
    assert_eq!(a.screen, Screen::ConfirmErase);
    assert!(matches!(press(&mut a, "bs bs borrar enter"), Outcome::Continue));
    assert!(matches!(press(&mut a, "bs bs bs bs bs bs bs bs bs BORRAR"), Outcome::Continue));
    match press(&mut a, "enter") {
        Outcome::Install(p, secrets) => {
            assert_eq!(p.username, "adrao");
            assert_eq!(secrets.password, "hunter22");
            assert_eq!(secrets.passphrase, "correct horse");
        }
        other => panic!("expected Install, got {other:?}"),
    }
}

#[test]
fn confirm_word_is_english_in_english() {
    let mut a = walked(None);
    a.lang = Lang::En;
    press(&mut a, "tab enter");
    assert!(matches!(press(&mut a, "BORRAR enter"), Outcome::Continue));
    assert!(matches!(press(&mut a, "bs bs bs bs bs bs ERASE enter"), Outcome::Install(..)));
}

#[test]
fn esc_on_the_confirmation_goes_back_to_the_summary() {
    let mut a = walked(None);
    press(&mut a, "tab enter BOR esc");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::ConfirmErase);
    assert!(!render(&mut a).contains("BOR▏"), "the typed text starts over");
}

#[test]
fn with_an_export_path_the_primary_button_saves_and_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.json");
    let mut a = walked(Some(path.clone()));
    let out = render(&mut a);
    assert!(out.contains("Guardar y salir") && !out.contains("Instalar"), "{out}");
    match press(&mut a, "tab enter") {
        Outcome::Export(p) => assert_eq!(p.hostname, "flux-pc"),
        other => panic!("expected Export, got {other:?}"),
    }
}

#[test]
fn s_saves_the_plan_without_secrets_and_toasts_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.json");
    let mut a = walked(Some(path.clone()));
    press(&mut a, "s");
    let toast = a.toast.clone().unwrap();
    assert!(toast.contains(path.to_str().unwrap()), "{toast}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("flux-pc") && !text.contains("hunter22") && !text.contains("correct horse"));
    assert_eq!(Plan::load(&path).unwrap().username, "adrao");
    assert!(render(&mut a).contains("saved.json"));
}

#[test]
fn saving_to_an_unwritable_path_says_so() {
    let mut a = walked(Some(PathBuf::from("/nonexistent-dir/plan.json")));
    press(&mut a, "s");
    assert!(a.toast.is_some());
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
}

#[test]
fn salir_button_asks_before_quitting() {
    let mut a = walked(None);
    press(&mut a, "tab right right enter");
    assert!(matches!(a.screen, Screen::Leave(_)));
    assert!(matches!(press(&mut a, "y"), Outcome::Quit));
}

#[test]
fn ctrl_c_quits_from_every_screen() {
    let mut a = walked(None);
    assert!(matches!(press(&mut a, "ctrl-c"), Outcome::Quit));
    press(&mut a, "tab enter");
    assert!(matches!(press(&mut a, "ctrl-c"), Outcome::Quit), "confirmation");
    let mut w = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    assert!(matches!(press(&mut w, "ctrl-c"), Outcome::Quit), "welcome");
    press(&mut w, "enter");
    assert!(matches!(press(&mut w, "ctrl-c"), Outcome::Quit), "a step");
}

#[test]
fn a_pasted_line_is_text_never_enter() {
    let mut a = walked(None);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    // Not a text screen: ignored.
    a.paste("Arch\n");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    press(&mut a, "esc down down down down down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    press(&mut a, "tab bs bs bs bs bs");
    a.paste("new\r\nuser\n");
    assert_eq!(a.screen, Screen::Step(StepId::User), "the newline must not submit the form");
    assert_eq!(a.user.username, "newuser");
}

#[test]
fn paste_goes_to_the_confirmation_word_and_never_confirms() {
    let mut a = walked(None);
    press(&mut a, "tab enter");
    a.paste("BORRAR\n");
    assert_eq!(a.screen, Screen::ConfirmErase);
    assert!(matches!(press(&mut a, "enter"), Outcome::Install(..)));
}

#[test]
fn paste_on_the_summary_does_nothing() {
    let mut a = walked(None);
    a.paste("s\nq\n");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(a.toast.is_none());
}

#[test]
fn small_terminal_keeps_the_summary() {
    let mut a = walked(None);
    let small = render_to_string(|f| a.draw(f), 60, 20);
    assert!(small.contains("60×20"));
    let out = render_to_string(|f| a.draw(f), 80, 24);
    assert!(out.contains("Instalar"), "{out}");
    let _ = KeyEvent::new(KeyCode::Null, KeyModifiers::NONE);
}

fn with_nvidia(p: Plan, status: NvidiaStatus) -> App {
    let mut inv = fixture_inventory();
    inv.nvidia = status;
    let mut a = App::new(inv, SIM, Lang::Es, Some(p), None);
    a.theme = Theme::new(Depth::True);
    a
}

#[test]
fn gpu_row_follows_the_distro_and_the_probe() {
    let supported = || NvidiaStatus::Supported("NVIDIA GeForce RTX 3050 Mobile".into());
    let mut a = with_nvidia(plan(&fixture_inventory()), supported());
    let out = render(&mut a);
    assert!(out.contains("GPU"), "{out}");
    assert!(out.contains("NVIDIA GeForce RTX 3050 Mobile · driver"), "{out}");
    assert!(out.contains("nvidia-open (chwd)"), "{out}");
    assert!(out.find("adrao @ flux-pc").unwrap() < out.find("GPU").unwrap());

    let mut arch = plan(&fixture_inventory());
    arch.distro = Distro::Arch;
    let out = render(&mut with_nvidia(arch, supported()));
    assert!(
        out.contains("NVIDIA GeForce RTX 3050 Mobile · driver")
            && out.contains("nvidia-open")
            && !out.contains("(chwd)"),
        "{out}"
    );

    let mut a = with_nvidia(plan(&fixture_inventory()), NvidiaStatus::PreTuring("NVIDIA GeForce GTX 1080".into()));
    let out = render(&mut a);
    assert!(out.contains("NVIDIA GeForce GTX 1080 · sin driver de"), "{out}");
    assert!(out.contains("(anterior a Turing)"), "{out}");
    assert_eq!(color_of(&mut a, "NVIDIA GeForce GTX 1080"), Some(rgb(WARN)));

    let mut a = with_nvidia(plan(&fixture_inventory()), NvidiaStatus::Absent);
    let out = render(&mut a);
    assert!(out.contains("Radeon RX 6800/6800 XT / 6900 XT · sin driver"), "{out}");

    let mut a = with_nvidia(plan(&fixture_inventory()), NvidiaStatus::Unknown("x".into()));
    let out = render(&mut a);
    assert!(out.contains("no se pudo revisar (lspci)"), "{out}");
    assert_eq!(color_of(&mut a, "no se pudo revisar"), Some(rgb(WARN)));
}

#[test]
fn enter_on_the_gpu_row_stays_on_the_summary() {
    let mut a = with_nvidia(plan(&fixture_inventory()), NvidiaStatus::Absent);
    press(&mut a, "down down down down down down down down down down down down");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(!a.return_to_summary);
}

fn real_ready(allow: bool) -> App {
    let mut a = loaded(flux_plan(), Mode::Real, None);
    a.allow_real_install = allow;
    a.secrets.password = "hunter22".into();
    a.secrets.password_again = "hunter22".into();
    a.secrets.passphrase = "correct horse".into();
    a.secrets.passphrase_again = "correct horse".into();
    a
}

fn flux_plan() -> Plan {
    let mut p = plan(&fixture_inventory());
    p.encrypt = true;
    p
}

#[test]
fn a_real_install_without_the_experimental_flag_is_blocked_and_says_why() {
    let mut a = real_ready(false);
    let out = render(&mut a);
    assert!(out.contains("--experimental-install"), "{out}");
    let outcome = press(&mut a, "tab enter");
    assert!(matches!(outcome, Outcome::Continue));
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(a.toast.is_some());
}

#[test]
fn a_real_install_with_the_experimental_flag_goes_on_to_the_confirmation() {
    let mut a = real_ready(true);
    let out = render(&mut a);
    assert!(!out.contains("--experimental-install"), "{out}");
    press(&mut a, "tab enter");
    assert_eq!(a.screen, Screen::ConfirmErase);
}
