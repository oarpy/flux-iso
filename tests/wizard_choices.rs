mod common;

use common::fixture_inventory;
use common::keys::press;
use common::render::render_to_string;
use flux_iso::i18n::Lang;
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::StepId;
use flux_iso::ui::app::{App, Screen};
use flux_iso::ui::theme::{DANGER, Depth, Theme};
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
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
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
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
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
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
}

#[test]
fn empty_password_blocks_enter() {
    let mut a = at_user();
    press(&mut a, "tab adrao enter");
    assert_eq!(a.screen, Screen::Step(StepId::User));
    assert_eq!(a.user.cursor, 2);
    assert!(a.toast.is_some());
}

// ---- After the user: the summary ----

#[test]
fn user_enter_goes_straight_to_the_summary() {
    let mut a = at_user();
    fill_user(&mut a);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    // Flux's own installer asks for the compositor and the apps on first boot.
    let out = render(&mut a);
    assert!(!out.contains("Compositor") && !out.contains("Apps"), "{out}");
}
