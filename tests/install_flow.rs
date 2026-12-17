mod common;

use common::keys::press;
use common::{LSBLK_TWO_DISKS, fixture_inventory, fixture_plan, fixture_runner};
use flux_iso::cli::Options;
use flux_iso::engine::exec::{Exec, SimExec};
use flux_iso::engine::log::Log;
use flux_iso::engine::{self, Ctx, Facts, Progress, Secrets, Step};
use flux_iso::i18n::{self, Lang};
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::validate::Problem;
use flux_iso::plan::{SecretsInput, StepId};
use flux_iso::probe::disks::{Availability, InUse};
use flux_iso::run::{self, Environment};
use flux_iso::ui::app::{App, Outcome, Screen};
use flux_iso::ui::screens::install::StepState;
use flux_iso::ui::screens::summary;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Duration;

const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn options() -> Options {
    Options { root: fixtures().join("root"), flux_dir: fixtures().join("flux"), ..Options::default() }
}

fn facts() -> Facts {
    Facts { root: true, live_iso: true, uefi: true, online: true, path: String::new() }
}

fn secrets_input(password: &str) -> SecretsInput {
    SecretsInput {
        password: password.into(),
        password_again: password.into(),
        passphrase: "correct horse".into(),
        passphrase_again: "correct horse".into(),
    }
}

fn forgotten(s: &SecretsInput) -> bool {
    [&s.password, &s.password_again, &s.passphrase, &s.passphrase_again].iter().all(|v| v.is_empty())
}

fn app(mode: Mode) -> App {
    let mut a = App::new(fixture_inventory(), mode, Lang::En, Some(fixture_plan()), None);
    a.lang = Lang::En;
    a
}

/// The fixture machine with `/data` mounted from the NVMe disk's second partition.
fn lsblk_with_nvme_mounted() -> String {
    let free = r#""size":1999000000000,"ro":false,"tran":null,"model":null,"fstype":"ntfs","mountpoints":[null]"#;
    assert!(LSBLK_TWO_DISKS.contains(free));
    LSBLK_TWO_DISKS.replace(free, &free.replace("[null]", r#"["/data"]"#))
}

fn environment<'a>(runner: &'a common::FakeRunner, log_dir: &Path) -> Environment<'a> {
    Environment { runner, log_dir: log_dir.to_path_buf(), delay: Duration::ZERO }
}

#[test]
fn prepare_install_refuses_a_disk_that_got_mounted_in_real_mode_only() {
    let plan = fixture_plan();
    let mut fresh = fixture_inventory();
    let nvme = fresh.disks.iter_mut().find(|d| d.id == plan.system_disk).unwrap();
    nvme.availability = Availability::InUse(InUse::Mounted("/".into()));
    let secrets = secrets_input("hunter22");
    let opts = Options { flux_dir: "../flux".into(), ..options() };

    let err = run::prepare_install(&opts, Mode::Real, &fresh, &plan, &secrets, facts()).err().unwrap();
    assert!(err.iter().any(|p| matches!(p, Problem::DiskInUse(id, _) if *id == plan.system_disk)), "{err:?}");

    let (ctx, _) = run::prepare_install(&opts, SIM, &fresh, &plan, &secrets, facts()).unwrap();
    assert!(ctx.flux_dir.is_absolute() && ctx.firstboot_dir.is_absolute(), "{:?}", ctx.flux_dir);
    assert!(ctx.flux_dir.ends_with("../flux"));
    // The context carries the inventory, so the engine's preflight validates the plan too.
    assert!(ctx.inventory.is_some());
}

#[test]
fn prepare_install_checks_the_secrets() {
    let plan = fixture_plan();
    let secrets = SecretsInput { password_again: "other".into(), ..secrets_input("hunter22") };
    let err = run::prepare_install(&options(), SIM, &fixture_inventory(), &plan, &secrets, facts()).err().unwrap();
    assert!(err.contains(&Problem::PasswordMismatch));
}

fn engine_context() -> (Ctx, Secrets) {
    let secrets = secrets_input("hunter22");
    run::prepare_install(&options(), SIM, &fixture_inventory(), &fixture_plan(), &secrets, facts()).unwrap()
}

/// Runs the engine to its end, feeding every event into a fresh app that began the install.
fn run_to_the_end(exec: Box<dyn Exec>) -> App {
    let (ctx, secrets) = engine_context();
    let mut a = app(SIM);
    a.begin_install(None);
    let rx = engine::spawn(ctx, secrets, exec, Log::memory());
    for p in rx.iter() {
        a.on_progress(p);
    }
    a
}

#[test]
fn the_engine_over_a_simulation_ends_on_the_done_screen_with_every_step_done() {
    let a = run_to_the_end(Box::new(SimExec::new(&fixtures().join("root"))));
    assert_eq!(a.screen, Screen::Done);
    assert!(a.install.steps.iter().all(|s| matches!(s, StepState::Done(_))), "{:?}", a.install.steps);
    assert!(a.install.total.is_some());
}

#[test]
fn a_failing_pacstrap_ends_on_the_failed_screen_naming_the_step() {
    let a = run_to_the_end(Box::new(SimExec::new(&fixtures().join("root")).fail_on("pacstrap")));
    assert_eq!(a.screen, Screen::Failed);
    assert_eq!(a.install.failure.as_ref().unwrap().step, Step::Packages);
}

#[test]
fn start_install_runs_the_engine_in_simulation_and_keeps_secrets_out_of_the_log() {
    let logs = tempfile::tempdir().unwrap();
    let runner = fixture_runner(LSBLK_TWO_DISKS);
    let mut a = app(SIM);
    // The password is the host name, which the engine logs: it must show as <oculta>.
    let secrets = secrets_input("flux-pc");
    a.secrets = secrets.clone();
    let rx = run::start_install(&mut a, &options(), &environment(&runner, logs.path()), fixture_plan(), secrets);
    let mut rx = Some(rx.expect("the engine starts"));
    assert_eq!(a.screen, Screen::Installing);
    assert!(forgotten(&a.secrets), "the app keeps no copy of the secrets");
    while rx.is_some() {
        run::drain_progress(&mut rx, &mut a);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(a.screen, Screen::Done);

    let path = a.install.log_path.clone().unwrap();
    assert!(path.starts_with(logs.path()) && path.file_name().unwrap().to_string_lossy().starts_with("install-"));
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("<oculta>") && !file.contains("flux-pc"), "the file leaked the secret");
    let screen: String = a.install.tail.iter().cloned().collect::<Vec<_>>().join("\n");
    assert!(screen.contains("<oculta>") && !screen.contains("flux-pc"), "the screen leaked the secret");
    assert!(!file.contains("correct horse") && !screen.contains("correct horse"));
}

#[test]
fn a_real_install_needs_the_experimental_flag_even_when_the_app_was_built_without_it() {
    let logs = tempfile::tempdir().unwrap();
    let runner = fixture_runner(LSBLK_TWO_DISKS);
    let mut a = app(Mode::Real);
    let rx = run::start_install(
        &mut a,
        &options(),
        &environment(&runner, logs.path()),
        fixture_plan(),
        secrets_input("hunter22"),
    );
    assert!(rx.is_none());
    assert_eq!(a.toast.as_deref(), Some(i18n::strings(Lang::En).need_experimental));
    assert_eq!(std::fs::read_dir(logs.path()).unwrap().count(), 0, "no log was created");
}

#[test]
fn a_disk_mounted_since_the_wizard_stops_a_real_install_before_anything_runs() {
    let logs = tempfile::tempdir().unwrap();
    let runner = fixture_runner(&lsblk_with_nvme_mounted());
    let mut a = app(Mode::Real);
    a.allow_real_install = true;
    let opts = Options { experimental_install: true, ..options() };
    let rx = run::start_install(
        &mut a,
        &opts,
        &environment(&runner, logs.path()),
        fixture_plan(),
        secrets_input("hunter22"),
    );
    assert!(rx.is_none());
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert_eq!(a.toast.as_deref(), Some(i18n::strings(Lang::En).toast_machine_changed));
    let nvme = a.inv.disks.iter().find(|d| d.id == fixture_plan().system_disk).unwrap();
    assert!(matches!(nvme.availability, Availability::InUse(_)), "the app now knows the disk is busy");
    assert_eq!(std::fs::read_dir(logs.path()).unwrap().count(), 0, "no log was created");
}

#[test]
fn a_log_that_cannot_be_created_toasts_and_stays() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, "x").unwrap();
    let runner = fixture_runner(LSBLK_TWO_DISKS);
    let mut a = app(SIM);
    let secrets = secrets_input("hunter22");
    a.secrets = secrets.clone();
    let rx = run::start_install(&mut a, &options(), &environment(&runner, &blocker), fixture_plan(), secrets);
    assert!(rx.is_none());
    assert!(a.toast.as_deref().unwrap().starts_with("Cannot create the log: "));
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert_eq!(a.secrets.password, "hunter22", "nothing started, so nothing was forgotten");
}

#[test]
fn retry_asks_for_the_secrets_again_before_the_engine_can_run() {
    let mut a = app(SIM);
    a.secrets = secrets_input("hunter22");
    assert!(summary::ready(&a));
    a.begin_install(None);
    a.on_progress(Progress::Failed(engine::Failure { step: Step::Packages, error: "boom".into() }));
    assert_eq!(a.screen, Screen::Failed);
    assert!(matches!(press(&mut a, "enter"), Outcome::Retry));

    run::retry(&mut a);
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert!(forgotten(&a.secrets));
    assert!(!summary::ready(&a), "Install stays disabled until the passwords are typed again");
    assert_eq!(a.toast.as_deref(), Some(i18n::strings(Lang::En).toast_retry_secrets));
    // Typing them again makes the plan installable again.
    a.secrets = secrets_input("hunter22");
    assert!(summary::ready(&a));
}

#[test]
fn leaving_after_a_failure_exits_4_even_with_ctrl_c() {
    let mut a = app(SIM);
    a.begin_install(None);
    a.on_progress(Progress::Failed(engine::Failure { step: Step::Packages, error: "boom".into() }));
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(matches!(a.handle(ctrl_c), Outcome::Quit));
    assert!(!run::is_interrupt(true, &a));
    assert_eq!(run::quit_code(&a), run::EXIT_INSTALL_FAILED);
    assert_eq!(run::EXIT_INSTALL_FAILED, 4);

    let mut other = app(SIM);
    other.screen = Screen::Done;
    assert!(run::is_interrupt(true, &other));
    assert_eq!(run::quit_code(&other), 0);
}

#[test]
fn an_engine_that_vanishes_is_a_failure_of_the_current_step() {
    let mut a = app(SIM);
    a.begin_install(None);
    let (tx, rx) = channel();
    tx.send(Progress::Started(Step::Partition)).unwrap();
    drop(tx);
    let mut rx = Some(rx);
    run::drain_progress(&mut rx, &mut a);
    assert!(rx.is_none());
    assert_eq!(a.screen, Screen::Failed);
    let failure = a.install.failure.clone().unwrap();
    assert_eq!(failure.step, Step::Partition);
    assert_eq!(failure.error, i18n::strings(Lang::En).engine_stopped);

    let mut early = app(SIM);
    early.begin_install(None);
    let (tx, rx) = channel::<Progress>();
    drop(tx);
    let mut rx = Some(rx);
    run::drain_progress(&mut rx, &mut early);
    assert_eq!(early.install.failure.unwrap().step, Step::Preflight);
}

#[test]
fn a_one_character_password_leaves_the_log_alone() {
    let logs = tempfile::tempdir().unwrap();
    let runner = fixture_runner(LSBLK_TWO_DISKS);
    let mut a = app(SIM);
    let secrets = secrets_input("a");
    a.secrets = secrets.clone();
    let rx = run::start_install(&mut a, &options(), &environment(&runner, logs.path()), fixture_plan(), secrets);
    let mut rx = Some(rx.expect("the engine starts"));
    while rx.is_some() {
        run::drain_progress(&mut rx, &mut a);
        std::thread::sleep(Duration::from_millis(5));
    }
    let file = std::fs::read_to_string(a.install.log_path.clone().unwrap()).unwrap();
    assert!(file.contains("pacstrap") && !file.contains("p<oculta>"), "{file}");
}

#[test]
fn quitting_after_a_failure_and_a_retry_still_exits_4() {
    let mut a = app(SIM);
    a.begin_install(None);
    a.on_progress(Progress::Failed(engine::Failure { step: Step::Packages, error: "boom".into() }));
    run::retry(&mut a);
    assert_eq!(a.screen, Screen::Step(StepId::Summary));
    assert_eq!(run::quit_code(&a), 4);
    assert!(!run::is_interrupt(true, &a));
    // A later install that finishes clears it.
    a.begin_install(None);
    a.on_progress(Progress::Done(Duration::from_secs(1)));
    assert_eq!(run::quit_code(&a), 0);
}

/// A simulation whose `pacstrap` panics.
struct PanickyExec(SimExec);

impl Exec for PanickyExec {
    fn mode(&self) -> flux_iso::engine::exec::ExecMode {
        self.0.mode()
    }
    fn run(&mut self, cmd: &flux_iso::engine::exec::Cmd, log: &Log) -> Result<(), flux_iso::engine::exec::ExecError> {
        if cmd.display().starts_with("pacstrap") {
            panic!("boom in pacstrap");
        }
        self.0.run(cmd, log)
    }
    fn output(
        &mut self,
        cmd: &flux_iso::engine::exec::Cmd,
        log: &Log,
    ) -> Result<String, flux_iso::engine::exec::ExecError> {
        self.0.output(cmd, log)
    }
    fn write_file(
        &mut self,
        path: &Path,
        mode: u32,
        body: &flux_iso::engine::exec::FileBody,
        log: &Log,
    ) -> Result<(), flux_iso::engine::exec::ExecError> {
        self.0.write_file(path, mode, body, log)
    }
    fn read(&self, path: &Path) -> Option<String> {
        self.0.read(path)
    }
    fn exists(&self, path: &Path) -> bool {
        self.0.exists(path)
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        self.0.resolve(path)
    }
}

#[test]
fn a_panicking_step_is_a_failed_step_and_the_cleanup_still_runs() {
    let (ctx, secrets) = engine_context();
    let mut exec = PanickyExec(SimExec::new(&fixtures().join("root")));
    let (tx, rx) = channel();
    let result = engine::run(&ctx, &secrets, &mut exec, &Log::memory(), Some(&tx));
    drop(tx);
    let failure = result.unwrap_err();
    assert_eq!(failure.step, Step::Packages);
    assert!(failure.error.contains("boom in pacstrap"), "{}", failure.error);
    let events: Vec<Progress> = rx.iter().collect();
    assert!(matches!(events.last(), Some(Progress::Failed(f)) if f.step == Step::Packages));
    let transcript = exec.0.transcript();
    assert!(transcript.contains("umount -R /mnt") && transcript.contains("cryptsetup close flux-home"), "{transcript}");
}

#[test]
fn erased_partuuids_survive_a_retry_and_reach_the_next_run() {
    let logs = tempfile::tempdir().unwrap();
    let runner = fixture_runner(LSBLK_TWO_DISKS);
    let mut a = app(SIM);
    a.begin_install(None);
    a.on_progress(Progress::Erased(vec!["old-1".into(), "old-2".into()]));
    a.on_progress(Progress::Failed(engine::Failure { step: Step::Packages, error: "boom".into() }));
    run::retry(&mut a);
    a.on_progress(Progress::Erased(vec!["old-2".into(), "new-1".into()]));
    assert_eq!(a.erased_partuuids, ["old-1", "old-2", "new-1"]);

    let secrets = secrets_input("hunter22");
    a.secrets = secrets.clone();
    let rx = run::start_install(&mut a, &options(), &environment(&runner, logs.path()), fixture_plan(), secrets);
    let rx = rx.expect("the engine starts");
    let erased = rx.iter().find_map(|p| if let Progress::Erased(v) = p { Some(v) } else { None });
    assert_eq!(erased.unwrap(), ["old-1", "old-2", "new-1"], "the engine starts from what earlier runs erased");
}
