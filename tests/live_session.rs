mod common;

use common::keys::press;
use common::{RecordingRunner, fixture_inventory};
use flux_iso::i18n::{self, Lang};
use flux_iso::live::{Live, RESUME_FILE, Resume, Session};
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::StepId;
use flux_iso::ui::app::{App, Outcome, Screen};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);

fn live(dir: &Path) -> Live {
    Live::new(Session::Console, dir.to_path_buf(), dir.join("run"), Box::new(RecordingRunner::default()))
}

fn app(dir: &Path) -> App {
    App::new(fixture_inventory(), SIM, Lang::Es, None, None).with_live(live(dir))
}

/// Welcome, the distro and the locale chosen: the timezone step is up.
fn at_timezone(a: &mut App) {
    press(a, "enter enter es_AR enter tab la-latin1 enter");
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
}

#[test]
fn relaunch_saves_the_wizard_and_resume_restores_it() {
    let t = tempfile::tempdir().unwrap();
    let mut a = app(t.path());
    at_timezone(&mut a);
    assert!(matches!(a.relaunch(StepId::Timezone), Outcome::Relaunch));
    let file = t.path().join("run").join(RESUME_FILE);
    assert!(file.exists());

    let mut b = App::new(fixture_inventory(), SIM, Lang::En, None, None);
    b.resume(Resume::load(&file).unwrap());
    assert_eq!(b.screen, Screen::Step(StepId::Timezone));
    assert_eq!(b.draft, a.draft);
    assert_eq!(b.toast, None);
}

#[test]
fn typed_passwords_are_never_saved_and_the_user_is_told() {
    let t = tempfile::tempdir().unwrap();
    let mut a = app(t.path());
    at_timezone(&mut a);
    a.secrets.password = "hunter2".into();
    assert!(matches!(a.relaunch(StepId::Timezone), Outcome::Relaunch));
    let file = t.path().join("run").join(RESUME_FILE);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("hunter2"));

    let mut b = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    b.resume(Resume::load(&file).unwrap());
    assert_eq!(b.toast.as_deref(), Some(i18n::strings(Lang::Es).toast_keyboard_retype));
}

#[test]
fn a_step_can_ask_for_a_relaunch_through_pending() {
    let t = tempfile::tempdir().unwrap();
    let mut a = app(t.path());
    at_timezone(&mut a);
    a.pending = Some(Outcome::Relaunch);
    assert!(matches!(press(&mut a, "down"), Outcome::Relaunch));
    assert!(a.pending.is_none());
}

#[test]
fn without_a_live_session_relaunch_does_nothing() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    assert!(matches!(a.relaunch(StepId::Timezone), Outcome::Continue));
}

#[test]
fn screens_have_slugs() {
    assert_eq!(Screen::Welcome.slug(), "welcome");
    assert_eq!(Screen::Step(StepId::Disk).slug(), "step-disk");
    assert_eq!(Screen::Step(StepId::Summary).slug(), "step-summary");
    assert_eq!(Screen::DiskSpace.slug(), "disk-space");
    assert_eq!(Screen::Leave(Box::new(Screen::Welcome)).slug(), "leave");
    assert_eq!(Screen::ConfirmErase.slug(), "confirm-erase");
}

fn live_with(session: Session, dir: &Path) -> (Live, Rc<RefCell<Vec<String>>>) {
    let rec = RecordingRunner::default();
    let calls = rec.calls.clone();
    // The fixture root has the kbd-model-map; the run dir is private to the test.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/root");
    (Live::new(session, root, dir.join("run"), Box::new(rec)), calls)
}

#[test]
fn picking_a_keymap_under_cage_relaunches_at_the_timezone() {
    let t = tempfile::tempdir().unwrap();
    let (mut l, _) = live_with(Session::Cage, t.path());
    l.env = Box::new(|_| None);
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None).with_live(l);
    assert!(matches!(press(&mut a, "enter enter es_AR enter tab la-latin1 enter"), Outcome::Relaunch));
    let r = Resume::load(&t.path().join("run").join(RESUME_FILE)).unwrap();
    assert_eq!(r.at, StepId::Timezone);
    assert_eq!(r.draft.keymap.as_deref(), Some("la-latin1"));
    assert!(t.path().join("run/xkb.env").exists());
}

#[test]
fn picking_a_keymap_on_the_console_runs_loadkeys() {
    let t = tempfile::tempdir().unwrap();
    let (l, calls) = live_with(Session::Console, t.path());
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None).with_live(l);
    assert!(matches!(press(&mut a, "enter enter es_AR enter tab la-latin1 enter"), Outcome::Continue));
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
    assert_eq!(*calls.borrow(), ["loadkeys la-latin1"]);
}

#[test]
fn without_live_the_keymap_runs_nothing() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    assert!(matches!(press(&mut a, "enter enter es_AR enter tab la-latin1 enter"), Outcome::Continue));
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
    assert!(a.pending.is_none());
}

#[test]
fn picking_the_layout_cage_already_runs_does_not_relaunch() {
    let t = tempfile::tempdir().unwrap();
    let (mut l, _) = live_with(Session::Cage, t.path());
    l.env = Box::new(|k| match k {
        "XKB_DEFAULT_LAYOUT" => Some("latam".to_string()),
        "XKB_DEFAULT_MODEL" => Some("pc105".to_string()),
        "XKB_DEFAULT_OPTIONS" => Some("terminate:ctrl_alt_bksp".to_string()),
        _ => None,
    });
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None).with_live(l);
    assert!(matches!(press(&mut a, "enter enter es_AR enter tab la-latin1 enter"), Outcome::Continue));
    assert_eq!(a.screen, Screen::Step(StepId::Timezone));
    assert!(a.pending.is_none());
    assert!(!t.path().join("run/xkb.env").exists());
}
