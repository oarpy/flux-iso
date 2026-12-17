mod common;

use common::fixture_inventory;
use common::keys::press;
use common::render::render_to_string;
use flux_iso::i18n::{self, Lang};
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::{Distro, StepId};
use flux_iso::ui::app::{App, Outcome, Screen};

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);

fn app() -> App {
    App::new(fixture_inventory(), SIM, Lang::Es, None, None)
}

fn render(app: &mut App, w: u16, h: u16) -> String {
    render_to_string(|f| app.draw(f), w, h)
}

#[test]
fn welcome_100x30() {
    let mut a = app();
    let out = render(&mut a, 100, 30);
    assert!(out.contains("Instalador del sistema"));
    assert!(out.contains("AMD Ryzen 7 5800X 8-Core Processor"));
    assert!(out.contains("32 GiB · 3 discos"));
    assert!(out.contains("Arranque UEFI"));
    assert!(out.contains("◆ Simulación · sin cambios"));
    insta::assert_snapshot!(out);
}

#[test]
fn bios_blocks_welcome_in_real_mode_only() {
    let mut inv = fixture_inventory();
    inv.uefi = false;
    let mut real = App::new(inv.clone(), Mode::Real, Lang::Es, None, None);
    let out = render(&mut real, 100, 30);
    assert!(out.contains(i18n::strings(Lang::Es).bios_unsupported));
    press(&mut real, "enter");
    assert_eq!(real.screen, Screen::Welcome);

    let mut sim = App::new(inv, SIM, Lang::Es, None, None);
    press(&mut sim, "enter");
    assert_eq!(sim.screen, Screen::Step(StepId::Distro));
}

#[test]
fn leave_dialog() {
    let mut a = app();
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    press(&mut a, "esc");
    assert!(matches!(a.screen, Screen::Leave(_)));
    assert!(render(&mut a, 100, 30).contains("¿Salir del instalador?"));
    press(&mut a, "n");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    assert!(matches!(press(&mut a, "esc y"), Outcome::Quit));
    assert!(matches!(press(&mut app(), "ctrl-c"), Outcome::Quit));
    let mut b = app();
    assert!(matches!(press(&mut b, "esc y"), Outcome::Quit));
}

#[test]
fn distro_step() {
    let mut a = app();
    press(&mut a, "enter");
    let out = render(&mut a, 100, 30);
    assert!(out.contains("x86-64-v3"));
    let cachy = out.find("CachyOS").unwrap();
    assert!(cachy < out.find("Arch Linux").unwrap());
    insta::assert_snapshot!(out);
    press(&mut a, "down enter");
    assert_eq!(a.draft.distro, Some(Distro::Arch));
    assert_eq!(a.screen, Screen::Step(StepId::Locale));
}

#[test]
fn locale_and_keyboard_step() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::En, None, None);
    press(&mut a, "enter enter");
    assert_eq!(a.screen, Screen::Step(StepId::Locale));
    press(&mut a, "es_AR");
    let out = render(&mut a, 100, 30);
    insta::assert_snapshot!(out);
    press(&mut a, "enter");
    assert_eq!(a.draft.locale.as_deref(), Some("es_AR.UTF-8"));
    assert_eq!(a.lang, Lang::Es);
    assert_eq!(a.screen, Screen::Step(StepId::Locale));
    press(&mut a, "tab la-latin1");
    press(&mut a, "enter");
    assert_eq!(a.draft.keymap.as_deref(), Some("la-latin1"));
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
}

#[test]
fn timezone_proposal_and_filter() {
    let mut a = app();
    press(&mut a, "enter enter es_AR enter tab la-latin1 enter");
    let out = render(&mut a, 100, 30);
    assert!(out.contains("America/Argentina/Buenos_Aires"));
    insta::assert_snapshot!(out);
    press(&mut a, "enter");
    assert_eq!(a.draft.timezone.as_deref(), Some("America/Argentina/Buenos_Aires"));
    assert_eq!(a.screen, Screen::Step(StepId::Disk));

    let mut b = app();
    press(&mut b, "enter enter es_AR enter tab la-latin1 enter Cordoba");
    press(&mut b, "enter");
    assert_eq!(b.draft.timezone.as_deref(), Some("America/Argentina/Cordoba"));
    // Esc walks back one step.
    press(&mut b, "esc");
    assert_eq!(b.screen, Screen::Step(StepId::Timezone));
}

#[test]
fn unknown_country_proposes_utc() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::En, None, None);
    press(&mut a, "enter enter en_US enter tab us enter");
    press(&mut a, "enter");
    assert_eq!(a.draft.timezone.as_deref(), Some("UTC"));
}

#[test]
fn tab_needs_the_required_steps() {
    let mut a = app();
    press(&mut a, "enter tab");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
    assert!(a.toast.is_some());
    assert!(render(&mut a, 100, 30).contains("Completá los pasos obligatorios"));
    press(&mut a, "down");
    assert!(a.toast.is_none());
}

#[test]
fn too_small_terminal_keeps_state() {
    let mut a = app();
    press(&mut a, "enter down enter");
    let out = render(&mut a, 70, 20);
    assert!(out.contains("Agrandá la terminal"));
    assert_eq!(a.screen, Screen::Step(StepId::Locale));
    assert!(render(&mut a, 100, 30).contains("Idioma y teclado"));
}

#[test]
fn loaded_plan_starts_at_summary_except_real_without_uefi() {
    let plan = flux_iso::plan::Plan {
        version: 1,
        distro: Distro::Cachyos,
        locale: "es_AR.UTF-8".into(),
        keymap: "la-latin1".into(),
        timezone: "America/Argentina/Buenos_Aires".into(),
        system_disk: flux_iso::plan::DiskId("/dev/disk/by-id/x".into()),
        home_disk: None,
        root_size_gib: None,
        filesystem: flux_iso::plan::Filesystem::Btrfs,
        encrypt: false,
        bootloader: flux_iso::plan::Bootloader::SystemdBoot,
        hostname: "flux".into(),
        username: "rao".into(),
        compositor: flux_iso::plan::Compositor::Hyprland,
        optional_pkgs: vec![],
    };
    let mut bios = fixture_inventory();
    bios.uefi = false;
    let real = App::new(bios.clone(), Mode::Real, Lang::Es, Some(plan.clone()), None);
    assert_eq!(real.screen, Screen::Welcome);
    let sim = App::new(bios, SIM, Lang::Es, Some(plan.clone()), None);
    assert_eq!(sim.screen, Screen::Step(StepId::Summary));
    let uefi = App::new(fixture_inventory(), Mode::Real, Lang::Es, Some(plan), None);
    assert_eq!(uefi.screen, Screen::Step(StepId::Summary));
}

fn welcome_with(status: flux_iso::probe::gpu::NvidiaStatus, lang: Lang, w: u16, h: u16) -> String {
    let mut inv = fixture_inventory();
    inv.nvidia = status;
    let mut a = App::new(inv, SIM, lang, None, None);
    render(&mut a, w, h)
}

fn collapsed(out: &str) -> String {
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn gpu_warnings_show_in_full_and_keep_the_start_line() {
    use flux_iso::probe::gpu::NvidiaStatus::*;
    for lang in [Lang::Es, Lang::En] {
        let s = i18n::strings(lang);
        let start = format!("▶ {}", s.menu_start);
        let pre = flux_iso::i18n::Strings::with_n(s.warn_pre_turing, "NVIDIA GeForce GTX 1080");
        for (w, h) in [(80, 24), (100, 30)] {
            let out = welcome_with(PreTuring("NVIDIA GeForce GTX 1080".into()), lang, w, h);
            assert!(collapsed(&out).contains(&pre), "{w}x{h} {lang:?}:\n{out}");
            assert!(out.contains(&start), "start line lost:\n{out}");
            assert!(out.lines().last().unwrap().contains(s.key_quit), "key bar lost:\n{out}");
            if (w, h) == (80, 24) && lang == Lang::Es {
                insta::assert_snapshot!(out);
            }

            let out = welcome_with(Unknown("lspci: not found".into()), lang, w, h);
            assert!(collapsed(&out).contains(s.warn_gpu_unknown), "{w}x{h} {lang:?}:\n{out}");
            assert!(out.contains(&start), "start line lost:\n{out}");
            assert!(out.lines().last().unwrap().contains(s.key_quit), "key bar lost:\n{out}");

            for ok in [Supported("NVIDIA GeForce RTX 3070".into()), Absent] {
                let out = collapsed(&welcome_with(ok, lang, w, h));
                assert!(!out.contains('▲'), "{out}");
            }
        }
    }
}
