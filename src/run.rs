//! The event loop: probe the machine, build the [`App`], drive it until it ends, and turn its outcome into an exit.

use crate::cli::Options;
use crate::engine::exec::{Cmd, Exec, RealExec, SimExec};
use crate::engine::log::Log;
use crate::engine::{self, Ctx, Facts, Progress, Secrets, Step};
use crate::i18n::{self, Lang, Strings};
use crate::live::{EXIT_RELAUNCH, Live, Resume};
use crate::mode::{self, Mode};
use crate::plan::validate::{Problem, validate_plan, validate_secrets};
use crate::plan::{Plan, SecretsInput, StepId};
use crate::probe::{self, Inventory, Runner, SystemRunner};
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::screens::install::FluxNow;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{EnterAlternateScreen, enable_raw_mode};
use std::io::stdout;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const POLL: Duration = Duration::from_millis(100);
const EXIT_PLAN: u8 = 2;
const EXIT_PROBE: u8 = 1;
pub const EXIT_INSTALL_FAILED: u8 = 4;
/// Pause after each simulated command, so the install screen can be watched.
const SIM_DELAY: Duration = Duration::from_millis(60);
const EXIT_CTRL_C: u8 = 130;

/// A failure before the screen starts: what to print and the exit code.
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub code: u8,
}

fn language(opts: &Options, env: &dyn Fn(&str) -> Option<String>) -> Result<Lang, Failure> {
    match opts.lang.as_deref() {
        Some("en") => Ok(Lang::En),
        Some("es") => Ok(Lang::Es),
        Some(other) => Err(Failure { message: format!("unknown language {other:?} (use en or es)"), code: EXIT_PLAN }),
        None => Ok(["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| env(k).filter(|v| !v.is_empty()))
            .map_or(Lang::En, |v| i18n::lang_for(&v))),
    }
}

/// Load the plan (if any), read the machine and build the app. The plan comes first so a bad file is reported
/// without touching the system.
pub fn build_app(opts: &Options, mode: Mode, runner: &dyn Runner) -> Result<App, Failure> {
    let lang = language(opts, &|k| std::env::var(k).ok())?;
    // `--root` reads disk links from another tree while `lsblk` and the engine see this machine: the disk shown
    // could differ from the disk erased.
    if mode == Mode::Real && opts.root != Path::new("/") {
        return Err(Failure {
            message: format!("--root {} is for development only; add --dry-run to use it", opts.root.display()),
            code: EXIT_PLAN,
        });
    }
    let loaded = match &opts.plan {
        Some(path) => Some(
            Plan::load(path).map_err(|e| Failure { message: format!("{}: {e}", path.display()), code: EXIT_PLAN })?,
        ),
        None => None,
    };
    let resume = match &opts.resume {
        Some(path) => Some(
            Resume::load(path).map_err(|e| Failure { message: format!("{}: {e}", path.display()), code: EXIT_PLAN })?,
        ),
        None => None,
    };
    let inv = probe::collect(&opts.root, runner)
        .map_err(|e| Failure { message: format!("cannot read this machine: {e}"), code: EXIT_PROBE })?;
    let mut app = App::new(inv, mode, lang, loaded, opts.export_plan.clone());
    app.allow_real_install = opts.experimental_install;
    if let Some(session) = opts.live {
        app = app.with_live(Live::system(session));
    }
    if let Some(r) = resume {
        app.resume(r);
        // Used once: a crash later must not replay an old wizard.
        if let Some(path) = &opts.resume {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(app)
}

/// Where install logs go: `/var/log/flux-iso` for real, else the user's state directory.
pub fn log_dir(mode: Mode, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    if mode == Mode::Real {
        return PathBuf::from("/var/log/flux-iso");
    }
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(state) = set("XDG_STATE_HOME") {
        PathBuf::from(state).join("flux-iso")
    } else if let Some(home) = set("HOME") {
        PathBuf::from(home).join(".local/state/flux-iso")
    } else {
        std::env::temp_dir().join("flux-iso")
    }
}

/// The engine's inputs, checked against the machine as it is now. The `Ctx` is built only here, with the fresh
/// inventory, so the engine's preflight checks the plan too.
pub fn prepare_install(
    opts: &Options,
    mode: Mode,
    fresh: &Inventory,
    plan: &Plan,
    secrets: &SecretsInput,
    facts: Facts,
) -> Result<(Ctx, Secrets), Vec<Problem>> {
    let mut problems = validate_plan(plan, fresh, &mode);
    problems.extend(validate_secrets(plan, secrets));
    if !problems.is_empty() {
        return Err(problems);
    }
    let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let ctx = Ctx::new(plan.clone(), fresh, absolute(&opts.flux_dir), absolute(&opts.firstboot_dir), facts);
    Ok((ctx, Secrets::from_input(plan, secrets)))
}

/// What `start_install` needs from the outside world.
pub struct Environment<'a> {
    pub runner: &'a dyn Runner,
    pub log_dir: PathBuf,
    /// Pause after each simulated command.
    pub delay: Duration,
}

fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Probe the machine again, check the plan against it and start the engine on its own thread. When something is
/// refused the app says why and nothing was touched; the receiver is returned only when the engine runs.
pub fn start_install(
    app: &mut App,
    opts: &Options,
    env: &Environment,
    plan: Plan,
    secrets: SecretsInput,
) -> Option<Receiver<Progress>> {
    let s = app.strings();
    if app.mode == Mode::Real && !opts.experimental_install {
        app.toast = Some(s.need_experimental.to_string());
        return None;
    }
    // A disk may have been mounted (or unplugged) since the wizard looked: the engine wipes what it is told to.
    let fresh = match probe::collect(&opts.root, env.runner) {
        Ok(fresh) => fresh,
        Err(_) => {
            app.toast = Some(s.toast_machine_changed.to_string());
            app.go(StepId::Summary);
            return None;
        }
    };
    let facts = Facts {
        root: mode::current_euid() == 0,
        live_iso: Path::new("/run/archiso").exists(),
        uefi: fresh.uefi,
        online: env.runner.online(),
        path: std::env::var("PATH").unwrap_or_default(),
    };
    let (mut ctx, engine_secrets) = match prepare_install(opts, app.mode, &fresh, &plan, &secrets, facts) {
        Ok(ready) => ready,
        Err(_) => {
            app.inv = fresh;
            app.go(StepId::Summary);
            app.toast = Some(s.toast_machine_changed.to_string());
            return None;
        }
    };
    let path = env.log_dir.join(format!("install-{}.log", unix_seconds()));
    let log = match Log::create(&path) {
        Ok(log) => log,
        Err(e) => {
            app.toast = Some(Strings::with_n(s.toast_log_failed, e));
            return None;
        }
    };
    // Whatever a command echoes, a secret never reaches the file or the screen.
    log.redact(std::iter::once(secrets.password.clone()).chain(plan.encrypt.then(|| secrets.passphrase.clone())));
    let exec: Box<dyn Exec> = if app.mode == Mode::Real {
        Box::new(RealExec)
    } else {
        Box::new(SimExec::new(&opts.root).with_delay(env.delay))
    };
    // A retry wipes the disks again; the firmware entries of the system erased the first time still go.
    ctx.erased_partuuids = app.erased_partuuids.clone();
    app.inv = fresh;
    // The engine has its own copy; asking again is how a retry gets them.
    app.secrets = SecretsInput::default();
    let rx = engine::spawn(ctx, engine_secrets, exec, log.clone());
    app.begin_install(log.path());
    app.install.plan = Some(plan);
    Some(rx)
}

/// Retry: the plan stays, the secrets do not; the summary asks for them again before anything runs.
pub fn retry(app: &mut App) {
    app.secrets = SecretsInput::default();
    app.confirm.typed.clear();
    app.go(StepId::Summary);
    app.toast = Some(app.strings().toast_retry_secrets.to_string());
}

/// Fold every pending engine event into the app. A sender that disappears before `Failed` or `Done` is a failure.
pub fn drain_progress(rx: &mut Option<Receiver<Progress>>, app: &mut App) {
    while let Some(r) = rx.as_ref() {
        match r.try_recv() {
            Ok(p) => {
                let last = matches!(p, Progress::Failed(_) | Progress::Done(_));
                app.on_progress(p);
                if last {
                    *rx = None;
                }
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                *rx = None;
                let step = app.install.current.unwrap_or(Step::Preflight);
                let error = app.strings().engine_stopped.to_string();
                app.on_progress(Progress::Failed(engine::Failure { step, error }));
            }
        }
    }
}

/// Give the terminal back: no bracketed paste, no raw mode, no alternate screen, cursor shown.
fn restore_terminal() {
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
}

/// Take the screen back after another program used the terminal.
fn reclaim_terminal(terminal: &mut ratatui::DefaultTerminal) -> std::io::Result<()> {
    enable_raw_mode()?;
    execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    terminal.clear()
}

/// "Install Flux now": the terminal goes to Flux's installer, inside the new system, and comes back to the final
/// screen. A simulation only says so.
fn install_flux(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let s = app.strings();
    let Some(plan) = app.install.plan.clone().filter(|_| app.mode == Mode::Real) else {
        app.toast = Some(s.sim_flux.to_string());
        return Ok(());
    };
    restore_terminal();
    let installed = crate::flux_now::run(Path::new(engine::TARGET), &plan.username, &plan.locale, s.flux_pause);
    reclaim_terminal(terminal)?;
    app.install.flux = if installed { FluxNow::Installed } else { FluxNow::Missing };
    app.install.button = 0;
    Ok(())
}

/// Leaving the final screen: unmount the new system and close its volumes (the install leaves them for
/// "Install Flux now"). A simulation mounted nothing.
fn release_target(app: &App) {
    let Some(plan) = app.install.plan.as_ref().filter(|_| app.screen == Screen::Done && app.mode == Mode::Real) else {
        return;
    };
    if let Err(e) = engine::release(plan, &mut RealExec, &Log::memory()) {
        eprintln!("flux-iso: {e}");
    }
}

/// How the loop ended.
enum End {
    Done(Box<Outcome>),
    CtrlC,
    Io(std::io::Error),
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App, opts: &Options) -> End {
    let env =
        Environment { runner: &SystemRunner, log_dir: log_dir(app.mode, &|k| std::env::var(k).ok()), delay: SIM_DELAY };
    let mut rx: Option<Receiver<Progress>> = None;
    let mut started = Instant::now();
    let mut ready = false;
    let mut last_screen = String::new();
    loop {
        drain_progress(&mut rx, app);
        // A scan or connect blocks: show "looking for networks" / "connecting" first.
        if app.busy()
            && let Err(e) = terminal.draw(|f| app.draw(f))
        {
            return End::Io(e);
        }
        let changed = app.tick(started.elapsed());
        if let Err(e) = terminal.draw(|f| app.draw(f)) {
            return End::Io(e);
        }
        if let Some(live) = &app.live {
            // Marker errors never stop the installer.
            if !ready {
                ready = live.mark_ready().is_ok();
            }
            let slug = app.screen.slug();
            if slug != last_screen && live.mark_screen(&slug).is_ok() {
                last_screen = slug;
            }
        }
        if changed {
            continue;
        }
        match event::poll(POLL) {
            Ok(false) => continue,
            Err(e) => return End::Io(e),
            Ok(true) => {}
        }
        match event::read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                let ctrl_c = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
                match app.handle(key) {
                    Outcome::Continue => {}
                    // Leaving after a failure is always exit 4, Ctrl+C included.
                    Outcome::Quit if is_interrupt(ctrl_c, app) => return End::CtrlC,
                    Outcome::Install(plan, secrets) => {
                        if let Some(r) = start_install(app, opts, &env, plan, secrets) {
                            rx = Some(r);
                            started = Instant::now();
                        }
                    }
                    Outcome::Retry => retry(app),
                    Outcome::InstallFlux => {
                        if let Err(e) = install_flux(terminal, app) {
                            return End::Io(e);
                        }
                    }
                    other => return End::Done(Box::new(other)),
                }
            }
            Ok(Event::Paste(text)) => app.paste(&text),
            // A resize just redraws on the next turn.
            Ok(_) => {}
            Err(e) => return End::Io(e),
        }
    }
}

pub fn run(opts: Options) -> ExitCode {
    let mode = mode::detect(opts.dry_run, mode::current_euid(), Path::new("/run/archiso"));
    let mut app = match build_app(&opts, mode, &SystemRunner) {
        Ok(app) => app,
        Err(f) => {
            eprintln!("flux-iso: {}", f.message);
            return ExitCode::from(f.code);
        }
    };

    let original = std::panic::take_hook();
    let mut terminal = ratatui::init();
    // `init` chained a hook that restores the screen; replace it with ours, which also turns paste mode off. Only
    // a panic of the UI thread may touch the terminal: the engine's panics are caught and shown as a failed step.
    drop(std::panic::take_hook());
    let ui_thread = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == ui_thread {
            restore_terminal();
            original(info);
        }
    }));
    let _ = execute!(stdout(), EnableBracketedPaste);
    let end = event_loop(&mut terminal, &mut app, &opts);
    restore_terminal();
    release_target(&app);

    match end {
        End::Done(outcome) => finish(*outcome, &opts, &app),
        End::CtrlC => ExitCode::from(EXIT_CTRL_C),
        End::Io(e) => {
            eprintln!("flux-iso: terminal error: {e}");
            ExitCode::from(1)
        }
    }
}

/// An install failed in this run (and is on screen or was retried from the summary).
fn failed_run(app: &App) -> bool {
    app.install_failed || app.screen == Screen::Failed
}

/// Whether a quit is the Ctrl+C exit. After a failure it is not: leaving then is always [`quit_code`].
pub fn is_interrupt(ctrl_c: bool, app: &App) -> bool {
    ctrl_c && !failed_run(app)
}

/// The exit code of a normal quit: 4 when the install had failed, else 0.
pub fn quit_code(app: &App) -> u8 {
    if failed_run(app) { EXIT_INSTALL_FAILED } else { 0 }
}

/// What to print and which code to exit with once the screen is gone.
fn finish(outcome: Outcome, opts: &Options, app: &App) -> ExitCode {
    match outcome {
        Outcome::Quit => ExitCode::from(quit_code(app)),
        Outcome::Continue | Outcome::Retry | Outcome::Install(..) | Outcome::InstallFlux => ExitCode::SUCCESS,
        Outcome::Reboot => reboot(app),
        Outcome::Relaunch => ExitCode::from(EXIT_RELAUNCH),
        Outcome::Export(plan) => {
            let Some(path) = &opts.export_plan else { return ExitCode::SUCCESS };
            match plan.save(path) {
                Ok(()) => {
                    println!("{}", path.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("flux-iso: {}: {e}", path.display());
                    ExitCode::from(1)
                }
            }
        }
    }
}

/// Real: restart the machine. Simulation: say so.
fn reboot(app: &App) -> ExitCode {
    if app.mode != Mode::Real {
        println!("{}", app.strings().sim_reboot);
        return ExitCode::SUCCESS;
    }
    match RealExec.run(&Cmd::new("systemctl", &["reboot"]), &Log::memory()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("flux-iso: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_dir_follows_the_mode_and_the_environment() {
        let sim = Mode::Simulation(mode::SimReason::DryRunFlag);
        let none = |_: &str| None;
        let state = |k: &str| (k == "XDG_STATE_HOME").then(|| "/s".to_string());
        let both = |k: &str| Some(if k == "HOME" { "/h" } else { "/s" }.to_string());
        let home = |k: &str| (k == "HOME").then(|| "/h".to_string());
        assert_eq!(log_dir(Mode::Real, &state), PathBuf::from("/var/log/flux-iso"));
        assert_eq!(log_dir(sim, &state), PathBuf::from("/s/flux-iso"));
        assert_eq!(log_dir(sim, &both), PathBuf::from("/s/flux-iso"));
        assert_eq!(log_dir(sim, &home), PathBuf::from("/h/.local/state/flux-iso"));
        assert_eq!(log_dir(sim, &none), std::env::temp_dir().join("flux-iso"));
    }

    #[test]
    fn language_flag_wins_then_the_environment() {
        let env = |k: &str| (k == "LANG").then(|| "es_AR.UTF-8".to_string());
        let none = |_: &str| None;
        let flag = |l: &str| Options { lang: Some(l.into()), ..Options::default() };
        assert_eq!(language(&flag("en"), &env), Ok(Lang::En));
        assert_eq!(language(&Options::default(), &env), Ok(Lang::Es));
        assert_eq!(language(&Options::default(), &none), Ok(Lang::En));
        assert_eq!(language(&flag("xx"), &none).unwrap_err().code, 2);
    }

    #[test]
    fn a_bad_plan_is_reported_before_the_machine_is_read() {
        struct NoRunner;
        impl Runner for NoRunner {
            fn output(&self, _: &str, _: &[&str]) -> std::io::Result<String> {
                panic!("the machine must not be read");
            }
            fn online(&self) -> bool {
                panic!("the machine must not be read");
            }
        }
        let opts = Options { plan: Some("nope.json".into()), lang: Some("en".into()), ..Options::default() };
        let f = build_app(&opts, Mode::Simulation(mode::SimReason::DryRunFlag), &NoRunner).err().unwrap();
        assert_eq!(f.code, 2);
        assert!(f.message.contains("nope.json"));
    }

    #[test]
    fn real_mode_refuses_another_root_before_the_machine_is_read() {
        struct NoRunner;
        impl Runner for NoRunner {
            fn output(&self, _: &str, _: &[&str]) -> std::io::Result<String> {
                panic!("the machine must not be read");
            }
            fn online(&self) -> bool {
                panic!("the machine must not be read");
            }
        }
        for root in ["/tmp/fixture", "relative", "/tmp/.."] {
            let opts = Options { root: root.into(), lang: Some("en".into()), ..Options::default() };
            let f = build_app(&opts, Mode::Real, &NoRunner).err().unwrap();
            assert_eq!(f.code, 2, "{root}");
            assert!(f.message.contains("--root") && f.message.contains("--dry-run"), "{}", f.message);
        }
    }
}
