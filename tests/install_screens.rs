mod common;

use common::keys::press;
use common::render::render_to_string;
use common::{fixture_inventory, fixture_plan};
use flux_iso::engine::{Failure, Progress, Step};
use flux_iso::i18n::{self, Lang};
use flux_iso::mode::{Mode, SimReason};
use flux_iso::ui::app::{App, Outcome, Screen};
use flux_iso::ui::screens::install::{self, FluxNow, StepState, mmss};
use flux_iso::ui::theme::{Depth, Theme};
use flux_iso::ui::widgets::comet_bar;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use std::time::Duration;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);
const LOG: &str = "/var/log/flux-iso/install-1.log";
const SIZES: [(u16, u16); 2] = [(100, 30), (80, 24)];

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn started(lang: Lang) -> App {
    let mut a = App::new(fixture_inventory(), SIM, lang, Some(fixture_plan()), None);
    a.lang = lang;
    a.theme = Theme::new(Depth::True);
    a.begin_install(Some(LOG.into()));
    a
}

/// Preflight done in 2 s, Partition running, two lines of output, 42 s on the clock.
fn running(lang: Lang) -> App {
    let mut a = started(lang);
    a.on_progress(Progress::Started(Step::Preflight));
    a.on_progress(Progress::Line("Preflight checks passed.".into()));
    a.on_progress(Progress::Finished(Step::Preflight, secs(2)));
    a.on_progress(Progress::Started(Step::Partition));
    a.on_progress(Progress::Line("$ wipefs --all --force /dev/nvme0n1".into()));
    a.tick(secs(42));
    a
}

fn failed(lang: Lang) -> App {
    let mut a = running(lang);
    for step in &Step::ALL[1..6] {
        a.on_progress(Progress::Finished(*step, secs(3)));
        a.on_progress(Progress::Started(Step::ALL[step.index() + 1]));
    }
    a.on_progress(Progress::Failed(Failure { step: Step::Packages, error: "pacstrap exited with code 1".into() }));
    a
}

fn done(lang: Lang) -> App {
    let mut a = running(lang);
    a.on_progress(Progress::Done(secs(750)));
    a
}

fn render(a: &mut App, w: u16, h: u16) -> String {
    render_to_string(|f| a.draw(f), w, h)
}

fn has_all(out: &str, needles: &[&str]) {
    for n in needles {
        assert!(out.contains(n), "missing `{n}` in\n{out}");
    }
}

/// The rail column of the screen as one line: wrapped names joined, times dropped.
fn rail_text(out: &str) -> String {
    let words: Vec<String> = out
        .lines()
        .map(|l| l.chars().take(41).collect::<String>())
        .flat_map(|l| l.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .filter(|w| !w.contains(':') || w.starts_with('$'))
        .collect();
    words.join(" ")
}

/// The right pane as one line: its rows joined, so text wrapped over rows reads whole.
fn pane_text(out: &str) -> String {
    let rows: Vec<String> = out.lines().skip(5).map(|l| l.chars().skip(44).collect::<String>()).collect();
    rows.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn running_screen_in_spanish() {
    let mut a = running(Lang::Es);
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(
            &out,
            &[
                "Simulando la instalación de CachyOS",
                "◆ CachyOS  ·  0:42  ·  5%",
                "◆ Simulación · sin cambios",
                "Salida",
                "Preflight checks passed.",
                "$ wipefs --all --force /dev/nvme0n1",
                "0:02",
            ],
        );
        assert!(pane_text(&out).contains("Paso 2 de 14 · Particionando los discos"), "{out}");
        let rail = rail_text(&out);
        for name in i18n::strings(Lang::Es).install_steps {
            assert!(rail.contains(name), "step name `{name}` cut at {w}x{h}\n{out}");
        }
        assert_eq!(out.matches('●').count(), 1, "{out}");
        assert_eq!(out.matches('○').count(), 12, "{out}");
        insta::assert_snapshot!(format!("running_es_{w}x{h}"), out);
    }
}

#[test]
fn running_screen_in_english() {
    let mut a = running(Lang::En);
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(&out, &["Simulating the install of CachyOS", "Output"]);
        assert!(pane_text(&out).contains("Step 2 of 14 · Partitioning the disks"), "{out}");
        let rail = rail_text(&out);
        for name in i18n::strings(Lang::En).install_steps {
            assert!(rail.contains(name), "step name `{name}` cut at {w}x{h}\n{out}");
        }
        insta::assert_snapshot!(format!("running_en_{w}x{h}"), out);
    }
}

#[test]
fn the_longest_step_names_stay_whole_with_their_times() {
    for lang in [Lang::Es, Lang::En] {
        let mut a = started(lang);
        for step in Step::ALL {
            a.on_progress(Progress::Started(step));
            a.on_progress(Progress::Finished(step, secs(750)));
        }
        a.on_progress(Progress::Started(Step::Flux));
        a.tick(secs(1800));
        let out = render(&mut a, 80, 24);
        let rail = rail_text(&out);
        for name in i18n::strings(lang).install_steps {
            assert!(rail.contains(name), "step name `{name}` cut\n{out}");
        }
        assert!(out.matches("12:30").count() >= 13, "{out}");
    }
}

#[test]
fn l_shows_the_full_log_and_l_goes_back() {
    let mut a = running(Lang::Es);
    for i in 0..60 {
        a.on_progress(Progress::Line(format!("line {i}")));
    }
    assert!(matches!(press(&mut a, "l"), Outcome::Continue));
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(&out, &["line 59", "Salida", "↑↓ desplazar", "l Atrás"]);
        assert!(!out.contains("Paso 2 de 14"), "{out}");
        insta::assert_snapshot!(format!("full_log_es_{w}x{h}"), out);
    }
    press(&mut a, "up up up");
    let out = render(&mut a, 100, 30);
    assert!(!out.contains("line 59"), "{out}");
    assert!(out.contains("line 56"), "{out}");
    press(&mut a, "down down down");
    assert!(render(&mut a, 100, 30).contains("line 59"));
    press(&mut a, "l");
    let out = render(&mut a, 100, 30);
    has_all(&out, &["Paso 2 de 14", "l log completo"]);
}

#[test]
fn ctrl_c_while_installing_only_shows_a_toast() {
    let mut a = running(Lang::Es);
    assert!(matches!(press(&mut a, "ctrl-c"), Outcome::Continue));
    assert_eq!(a.screen, Screen::Installing);
    let out = render(&mut a, 100, 30);
    assert!(out.contains("La instalación no se puede interrumpir"), "{out}");
    let out = render(&mut a, 80, 24);
    assert!(out.contains("La instalación no se puede interrumpir"), "{out}");
    press(&mut a, "x");
    assert!(!render(&mut a, 100, 30).contains("no se puede interrumpir"));
}

#[test]
fn progress_while_the_terminal_is_too_small_shows_when_it_grows() {
    let mut a = running(Lang::Es);
    let small = render(&mut a, 60, 20);
    assert!(small.contains("60×20"), "{small}");
    a.on_progress(Progress::Finished(Step::Partition, secs(5)));
    let out = render(&mut a, 100, 30);
    assert!(out.contains("0:05"), "{out}");
    assert_eq!(a.install.steps[1], StepState::Done(secs(5)));
}

#[test]
fn a_failure_stops_on_the_error_screen() {
    for lang in [Lang::Es, Lang::En] {
        let mut a = failed(lang);
        assert_eq!(a.screen, Screen::Failed);
        for (w, h) in SIZES {
            let out = render(&mut a, w, h);
            let s = i18n::strings(lang);
            let title = format!("{}{}", s.fail_title.trim_end_matches("{}"), s.install_steps[6]);
            has_all(
                &out,
                &[
                    &title,
                    "pacstrap exited with code 1",
                    s.fail_disks.split_whitespace().next_back().unwrap(),
                    s.btn_retry,
                    s.btn_view_log,
                    s.btn_quit,
                    "✕",
                ],
            );
            // The path and the sentences are whole, wrapped or not.
            let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
            let sentence = s.fail_disks.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                flat.contains(&sentence)
                    || s.fail_disks.split(". ").all(|part| {
                        let part = part.trim_end_matches('.');
                        // each sentence may be wrapped over lines: all its words appear in order
                        let mut rest = flat.as_str();
                        part.split_whitespace().all(|w| match rest.find(w) {
                            Some(i) => {
                                rest = &rest[i + w.len()..];
                                true
                            }
                            None => false,
                        })
                    }),
                "{out}"
            );
            assert!(flat.contains("Log:") && out.contains(LOG), "{out}");
            if lang == Lang::Es {
                insta::assert_snapshot!(format!("failed_es_{w}x{h}"), out);
            }
        }
        let out = render(&mut a, 100, 30);
        assert!(out.contains(&format!("Log: {LOG}")), "{out}");
    }
}

#[test]
fn failed_buttons() {
    assert!(matches!(press(&mut failed(Lang::Es), "enter"), Outcome::Retry));
    let mut a = failed(Lang::Es);
    assert!(matches!(press(&mut a, "right enter"), Outcome::Continue));
    assert!(a.install.show_log);
    let out = render(&mut a, 100, 30);
    assert!(out.contains("Preflight checks passed."), "{out}");
    press(&mut a, "esc");
    assert!(!a.install.show_log);
    assert!(matches!(press(&mut failed(Lang::Es), "right right enter"), Outcome::Quit));
    assert!(matches!(press(&mut failed(Lang::Es), "ctrl-c"), Outcome::Quit));
}

#[test]
fn a_long_failure_keeps_the_buttons_and_the_log_line() {
    let mut a = running(Lang::Es);
    a.on_progress(Progress::Failed(Failure { step: Step::Flux, error: "x ".repeat(300) }));
    let out = render(&mut a, 80, 24);
    has_all(&out, &["Reintentar", "Ver log", "Salir", LOG, "Falló: Preparando Flux para el", "primer arranque"]);
}

#[test]
fn the_final_screen() {
    let mut a = done(Lang::Es);
    assert_eq!(a.screen, Screen::Done);
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(
            &out,
            &[
                "Simulación completa",
                "12:30",
                "CachyOS",
                "Samsung SSD 980 PRO 2TB",
                "Usuario           adrao",
                "Flux se instala en el primer arranque, o ahora mismo.",
                "Al reiniciar, sacá el USB de instalación.",
                "▶ Instalar Flux ahora",
                "Reiniciar",
                "Salir a la terminal",
                "Tiempo total",
            ],
        );
        insta::assert_snapshot!(format!("done_es_{w}x{h}"), out);
    }
    let out = render(&mut done(Lang::En), 80, 24);
    has_all(
        &out,
        &["Simulation complete", "Total time", "When it restarts, remove the installation USB.", "Install Flux now"],
    );
    insta::assert_snapshot!("done_en_80x24", out);
}

#[test]
fn restart_asks_to_remove_the_usb_first() {
    let mut a = done(Lang::Es);
    assert!(matches!(press(&mut a, "right enter"), Outcome::Continue));
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        let flat = out.lines().map(|l| l.replace(['│', '╭', '╮', '╰', '╯', '─'], " ")).collect::<Vec<_>>().join(" ");
        let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains("Sacá el USB de instalación y presioná Enter para reiniciar."), "{out}");
        has_all(&out, &["Enter Reiniciar", "Esc Atrás"]);
        insta::assert_snapshot!(format!("reboot_modal_es_{w}x{h}"), out);
    }
    press(&mut a, "esc");
    assert!(!a.install.confirm_reboot);
    assert!(matches!(press(&mut a, "enter enter"), Outcome::Reboot));
    assert!(matches!(press(&mut done(Lang::Es), "right right enter"), Outcome::Quit));
    assert!(matches!(press(&mut done(Lang::Es), "right right right enter"), Outcome::Quit));
    assert!(matches!(press(&mut done(Lang::Es), "ctrl-c"), Outcome::Quit));
}

#[test]
fn flux_can_be_installed_from_the_final_screen() {
    let mut a = done(Lang::Es);
    assert!(matches!(press(&mut a, "enter"), Outcome::InstallFlux));
    assert!(!a.install.confirm_reboot);

    // Installed: the button goes, Enter restarts.
    let mut a = done(Lang::Es);
    a.install.flux = FluxNow::Installed;
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(&out, &["Flux quedó instalado", "▶ Reiniciar", "Salir a la terminal"]);
        assert!(!out.contains("Instalar Flux ahora"), "{out}");
        insta::assert_snapshot!(format!("done_flux_installed_es_{w}x{h}"), out);
    }
    press(&mut a, "enter");
    assert!(a.install.confirm_reboot);
    assert!(matches!(press(&mut done_with(FluxNow::Installed), "right enter"), Outcome::Quit));

    // Not finished: the first boot installs it, and it can be tried again.
    let mut a = done_with(FluxNow::Missing);
    let out = render(&mut a, 80, 24);
    has_all(&out, &["Flux no se instaló: se va a instalar en el primer arranque.", "▶ Instalar Flux ahora"]);
    insta::assert_snapshot!("done_flux_missing_es_80x24", out);
    assert!(matches!(press(&mut a, "enter"), Outcome::InstallFlux));
}

fn done_with(flux: FluxNow) -> App {
    let mut a = done(Lang::Es);
    a.install.flux = flux;
    a
}

#[test]
fn times_and_the_bar() {
    assert_eq!(mmss(secs(2)), "0:02");
    assert_eq!(mmss(secs(750)), "12:30");
    assert_eq!(mmss(secs(3723)), "1:02:03");
    let mut a = started(Lang::Es);
    for step in &Step::ALL[..6] {
        a.on_progress(Progress::Finished(*step, secs(1)));
    }
    assert_eq!(install::ratio(&a.install), 7.0 / 20.0);
    for step in Step::ALL {
        assert!(install::ratio(&a.install) < 1.0, "{step:?}");
        a.on_progress(Progress::Finished(step, secs(1)));
    }
    assert_eq!(install::ratio(&a.install), 1.0);
}

#[test]
fn the_tail_keeps_the_last_500_lines() {
    let mut a = started(Lang::Es);
    for i in 0..700 {
        a.on_progress(Progress::Line(format!("l{i}")));
    }
    assert_eq!(a.install.tail.len(), 500);
    assert_eq!(a.install.tail.front().unwrap(), "l200");
}

#[test]
fn the_comet_moves_over_the_track() {
    let theme = Theme::new(Depth::True);
    let at = |tick: usize| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 1));
        comet_bar(Rect::new(0, 0, 20, 1), &mut buf, &theme, tick);
        (0..20).map(|x| buf[(x, 0)].symbol().to_string()).collect::<String>()
    };
    assert_eq!(at(5), "━━━━━━──────────────");
    assert_eq!(at(7), "──━━━━━━────────────");
    assert_eq!(at(0), "━───────────────────");
    assert_eq!(at(24), "───────────────────━");
    assert_eq!(at(25), "────────────────────");
    assert_eq!(at(26), at(0));
    assert_ne!(at(10), at(11));
}

#[test]
fn a_real_install_shows_its_title_and_the_log_path_instead_of_the_badge() {
    let mut a = App::new(fixture_inventory(), Mode::Real, Lang::Es, Some(fixture_plan()), None);
    a.theme = Theme::new(Depth::True);
    a.begin_install(Some(LOG.into()));
    a.on_progress(Progress::Started(Step::Preflight));
    for (w, h) in SIZES {
        let out = render(&mut a, w, h);
        has_all(&out, &["Instalando CachyOS", LOG, "l log completo"]);
        assert!(!out.contains("Simulación"), "{out}");
    }
    a.on_progress(Progress::Done(secs(3)));
    let out = render(&mut a, 80, 24);
    assert!(out.contains("Instalación completa"), "{out}");
}
