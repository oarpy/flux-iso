//! The event loop: probe the machine, build the [`App`], drive it until it ends, and turn its outcome into an exit.

use crate::cli::Options;
use crate::i18n::{self, Lang};
use crate::mode::{self, Mode};
use crate::plan::Plan;
use crate::probe::{self, Runner, SystemRunner};
use crate::ui::app::{App, Outcome};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::execute;
use std::io::stdout;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);
const EXIT_PLAN: u8 = 2;
const EXIT_PROBE: u8 = 1;
const EXIT_NO_ENGINE: u8 = 3;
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
    let loaded = match &opts.plan {
        Some(path) => Some(
            Plan::load(path).map_err(|e| Failure { message: format!("{}: {e}", path.display()), code: EXIT_PLAN })?,
        ),
        None => None,
    };
    let inv = probe::collect(&opts.root, &opts.flux_dir, runner)
        .map_err(|e| Failure { message: format!("cannot read this machine: {e}"), code: EXIT_PROBE })?;
    Ok(App::new(inv, mode, lang, loaded, opts.export_plan.clone()))
}

/// Give the terminal back: no bracketed paste, no raw mode, no alternate screen, cursor shown.
fn restore_terminal() {
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
}

/// How the loop ended.
enum End {
    Done(Box<Outcome>),
    CtrlC,
    Io(std::io::Error),
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> End {
    loop {
        if let Err(e) = terminal.draw(|f| app.draw(f)) {
            return End::Io(e);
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
                    Outcome::Quit if ctrl_c => return End::CtrlC,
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

    let mut terminal = ratatui::init();
    // `init` installed a hook that restores the screen; ours also turns paste mode off, and runs first.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));
    let _ = execute!(stdout(), EnableBracketedPaste);
    let end = event_loop(&mut terminal, &mut app);
    restore_terminal();

    match end {
        End::Done(outcome) => finish(*outcome, &opts),
        End::CtrlC => ExitCode::from(EXIT_CTRL_C),
        End::Io(e) => {
            eprintln!("flux-iso: terminal error: {e}");
            ExitCode::from(1)
        }
    }
}

/// What to print and which code to exit with once the screen is gone.
fn finish(outcome: Outcome, opts: &Options) -> ExitCode {
    match outcome {
        Outcome::Quit | Outcome::Continue | Outcome::Retry | Outcome::Reboot => ExitCode::SUCCESS,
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
        Outcome::Install(..) => {
            eprintln!("flux-iso: the installation engine is not built yet (plan 3)");
            ExitCode::from(EXIT_NO_ENGINE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
