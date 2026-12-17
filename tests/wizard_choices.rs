mod common;

use common::fixture_inventory;
use common::keys::press;
use common::render::render_to_string;
use flux_iso::i18n::Lang;
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::{Compositor, StepId};
use flux_iso::ui::app::{App, Screen};
use flux_iso::ui::theme::{DANGER, Depth, Theme, VIOLET};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);
const TO_STORAGE: &str = "enter enter es_AR enter tab la-latin1 enter enter enter down down enter";

fn at_user() -> App {
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    a.theme = Theme::new(Depth::True);
    press(&mut a, TO_STORAGE);
    assert_eq!(a.screen, Screen::Step(StepId::Storage));
    press(&mut a, "down down enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    a
}

fn fill_user(a: &mut App) {
    // The hostname starts as "flux".
    press(a, "bs bs bs bs flux-pc tab adrao tab hunter22 tab hunter22");
}

fn at_compositor() -> App {
    let mut a = at_user();
    fill_user(&mut a);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Compositor));
    a
}

fn at_apps() -> App {
    let mut a = at_compositor();
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Apps));
    a
}

fn render_size(app: &mut App, w: u16, h: u16) -> String {
    render_to_string(|f| app.draw(f), w, h)
}

fn render(app: &mut App) -> String {
    render_size(app, 100, 30)
}

/// Colour of the first cell of `needle` in a 100x30 frame.
fn color_of(app: &mut App, needle: &str) -> Option<Color> {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buf = terminal.backend().buffer();
    for y in 0..30 {
        let row: String = (0..100).map(|x| buf[(x, y)].symbol().to_string()).collect();
        if let Some(at) = row.find(needle) {
            let x = row[..at].chars().count() as u16;
            return Some(buf[(x, y)].fg);
        }
    }
    None
}

fn rgb(c: flux_iso::ui::theme::Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

// ---- User ----

#[test]
fn user_screen_has_four_fields_and_tab_moves_between_them() {
    let mut a = at_user();
    let out = render(&mut a);
    for label in ["Nombre del equipo", "Usuario", "Contraseña", "Repetir"] {
        assert!(out.contains(label), "{label}");
    }
    assert_eq!(a.user.cursor, 0);
    press(&mut a, "tab");
    assert_eq!(a.user.cursor, 1);
    press(&mut a, "down");
    assert_eq!(a.user.cursor, 2);
    press(&mut a, "up");
    assert_eq!(a.user.cursor, 1);
    press(&mut a, "tab tab tab");
    assert_eq!(a.user.cursor, 0);
    insta::assert_snapshot!(render(&mut a));
}

#[test]
fn invalid_hostname_shows_the_rule_in_danger_and_blocks_enter() {
    let mut a = at_user();
    fill_user(&mut a);
    press(&mut a, "up up up A");
    assert_eq!(a.user.cursor, 0);
    let out = render(&mut a);
    assert!(out.contains("Equipo: minúsculas, números y guiones"));
    assert_eq!(color_of(&mut a, "Equipo: minúsculas"), Some(rgb(DANGER)));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert!(a.draft.hostname.is_none());
    press(&mut a, "bs");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Compositor));
}

#[test]
fn invalid_hostname_rule_is_fully_visible_at_80x24() {
    let mut a = at_user();
    press(&mut a, "A");
    let out = render_size(&mut a, 80, 24);
    let flat = out.split('\n').map(|l| l.split('│').next_back().unwrap_or("").trim()).collect::<Vec<_>>().join(" ");
    for word in ["Equipo:", "minúsculas,", "números", "guiones", "63", "principio", "final."] {
        assert!(flat.contains(word), "{word} in {flat}");
    }
    assert_eq!(out.lines().count(), 24);
    insta::assert_snapshot!(out);
}

#[test]
fn invalid_and_reserved_usernames_are_explained() {
    let mut a = at_user();
    press(&mut a, "tab 1abc");
    assert!(render(&mut a).contains("Usuario: minúsculas, números"));
    assert_eq!(color_of(&mut a, "Usuario: minúsculas"), Some(rgb(DANGER)));
    press(&mut a, "bs bs bs bs root");
    let out = render(&mut a);
    assert!(out.contains("Ese nombre lo reserva el sistema"));
    assert!(!out.contains("Usuario: minúsculas"));
    press(&mut a, "tab hunter22 tab hunter22 enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert!(a.draft.username.is_none());
}

#[test]
fn passwords_are_masked_and_a_mismatch_blocks_enter() {
    let mut a = at_user();
    press(&mut a, "tab adrao tab hunter22 tab hunter2");
    let out = render(&mut a);
    assert!(out.contains("••••••••"));
    assert!(!out.contains("hunter"));
    assert!(out.contains("no coinciden"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert!(a.toast.is_some());
    press(&mut a, "2");
    assert!(render(&mut a).contains("✓ coinciden"));
    // Nothing secret leaks into the draft; the passwords live in `secrets`.
    assert_eq!(a.secrets.password, "hunter22");
    assert!(!format!("{:?}", a.draft).contains("hunter"));
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Compositor));
    assert_eq!(a.draft.hostname.as_deref(), Some("flux"));
    assert_eq!(a.draft.username.as_deref(), Some("adrao"));
}

#[test]
fn password_with_space_and_unicode_is_stored_verbatim() {
    let mut a = at_user();
    press(&mut a, "tab adrao tab contraseña space segura tab contraseña space segura");
    assert_eq!(a.secrets.password, "contraseña segura");
    assert_eq!(a.secrets.password_again, "contraseña segura");
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Compositor));
}

#[test]
fn empty_password_blocks_enter() {
    let mut a = at_user();
    press(&mut a, "tab adrao enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.user.cursor, 2);
    assert!(a.toast.is_some());
}

// ---- Compositor ----

#[test]
fn compositor_lists_the_five_with_hyprland_preselected() {
    let mut a = at_compositor();
    let out = render(&mut a);
    let pos: Vec<usize> = Compositor::ALL.iter().map(|c| out.find(c.label()).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(a.draft.compositor, Some(Compositor::Hyprland));
    assert_eq!(out.matches("se instala en el primer arranque").count(), 2);
    assert_eq!(color_of(&mut a, "se instala en el primer arranque"), Some(rgb(flux_iso::ui::theme::DIM)));
    insta::assert_snapshot!(out);
}

#[test]
fn compositor_choice_is_kept() {
    let mut a = at_compositor();
    press(&mut a, "down down enter");
    assert_eq!(a.draft.compositor, Some(Compositor::Sway));
    assert_eq!(a.screen, Screen::Step(StepId::Apps));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Compositor));
    assert_eq!(a.compositor.cursor, 2);
}

#[test]
fn compositor_fits_at_80x24() {
    let mut a = at_compositor();
    let out = render_size(&mut a, 80, 24);
    for c in Compositor::ALL {
        assert!(out.contains(c.label()));
    }
    assert_eq!(out.matches("se instala en el primer arranque").count(), 2);
}

// ---- Apps ----

#[test]
fn apps_show_categories_in_catalog_order_with_aur_tags() {
    let mut a = at_apps();
    let out = render(&mut a);
    let first = out.find("AI AGENTS").unwrap_or(usize::MAX).min(out.find("AGENTES DE IA").unwrap_or(usize::MAX));
    assert!(first < usize::MAX);
    assert!(out.contains("Claude Code"));
    assert!(out.contains("AUR"));
    assert!(out.contains("0 elegidas"));
    assert_eq!(color_of(&mut a, "AI AGENTS").or(color_of(&mut a, "AGENTES DE IA")), Some(rgb(VIOLET)));
    insta::assert_snapshot!(out);
}

#[test]
fn space_toggles_and_the_count_follows() {
    let mut a = at_apps();
    press(&mut a, "space");
    assert!(render(&mut a).contains("1 elegida"));
    assert_eq!(a.draft.optional_pkgs, vec!["claude-code"]);
    press(&mut a, "space");
    assert!(a.draft.optional_pkgs.is_empty());
}

#[test]
fn slash_filters_by_label_and_name_and_esc_only_leaves_the_filter() {
    let mut a = at_apps();
    press(&mut a, "/ zen");
    let out = render(&mut a);
    assert!(out.contains("Zen Browser"));
    assert!(!out.contains("Claude Code"));
    assert!(!out.contains("Firefox"));
    press(&mut a, "esc");
    assert_eq!(a.screen, Screen::Step(StepId::Apps));
    press(&mut a, "space");
    assert_eq!(a.draft.optional_pkgs, vec!["zen-browser-bin"]);
    // By package name, case-insensitive.
    let mut b = at_apps();
    press(&mut b, "/ GITHUB-CLI");
    assert!(render(&mut b).contains("GitHub CLI"));
    assert!(!render(&mut b).contains("Zen Browser"));
    // Backspace on an empty query does nothing, Esc outside the filter goes back.
    let mut c = at_apps();
    press(&mut c, "/ bs");
    assert_eq!(c.screen, Screen::Step(StepId::Apps));
    press(&mut c, "esc esc");
    assert_eq!(c.screen, Screen::Step(StepId::Compositor));
}

#[test]
fn selection_is_stored_in_catalog_order() {
    let mut a = at_apps();
    press(&mut a, "/ zen");
    press(&mut a, "esc space");
    press(&mut a, "/ claude-code");
    press(&mut a, "esc space");
    assert_eq!(a.draft.optional_pkgs, vec!["claude-code", "zen-browser-bin"]);
    let out = render(&mut a);
    assert!(out.contains("2 elegidas"));
}

#[test]
fn enter_goes_to_the_summary() {
    let mut a = at_apps();
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(a.draft.optional_pkgs.is_empty());
}

#[test]
fn apps_the_catalog_no_longer_has_stay_selected() {
    let mut a = at_apps();
    a.draft.optional_pkgs = vec!["gone-app".into()];
    a.go(StepId::Apps);
    press(&mut a, "space");
    assert_eq!(a.draft.optional_pkgs, vec!["claude-code", "gone-app"]);
}

#[test]
fn apps_fit_at_80x24() {
    let mut a = at_apps();
    press(&mut a, "space");
    let out = render_size(&mut a, 80, 24);
    assert!(out.contains("Claude Code"));
    assert!(out.contains("1 elegida"));
}
