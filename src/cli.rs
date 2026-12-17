//! The command line: hand-written, no parser crate.

use crate::live::Session;
use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: flux-iso [OPTIONS]

Installs Arch/CachyOS with the Flux desktop shell.

Options:
  --dry-run               Never change the system, even as root on the live ISO
  --plan FILE             Load an install plan (JSON) and start at the summary
  --export-plan FILE      Write the finished plan to FILE instead of installing
  --live cage|console     Run as the live ISO session (marker files, live keymap, relaunch)
  --resume FILE           Continue the wizard from a relaunch file (written by the installer itself)
  --lang LANG             Interface language: en or es
  --experimental-install  Allow the install engine to run
  --flux-dir DIR          Where the Flux payload lives (default /usr/share/flux-iso/flux)
  --firstboot-dir DIR     Where the first-boot files live (default /usr/share/flux-iso/firstboot)
  --root DIR              Read the machine from under DIR (default /; for development)
  -h, --help              Show this help
  -V, --version           Show the version";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub dry_run: bool,
    pub plan: Option<PathBuf>,
    pub export_plan: Option<PathBuf>,
    pub lang: Option<String>,
    pub experimental_install: bool,
    pub flux_dir: PathBuf,
    pub firstboot_dir: PathBuf,
    pub root: PathBuf,
    pub live: Option<Session>,
    pub resume: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            dry_run: false,
            plan: None,
            export_plan: None,
            lang: None,
            experimental_install: false,
            flux_dir: PathBuf::from("/usr/share/flux-iso/flux"),
            firstboot_dir: PathBuf::from("/usr/share/flux-iso/firstboot"),
            root: PathBuf::from("/"),
            live: None,
            resume: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Run(Options),
    Help,
    Version,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value =
            |name: &str| args.next().filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--dry-run" => options.dry_run = true,
            "--experimental-install" => options.experimental_install = true,
            "--plan" => options.plan = Some(value("--plan")?.into()),
            "--export-plan" => options.export_plan = Some(value("--export-plan")?.into()),
            "--lang" => options.lang = Some(value("--lang")?),
            "--flux-dir" => options.flux_dir = value("--flux-dir")?.into(),
            "--firstboot-dir" => options.firstboot_dir = value("--firstboot-dir")?.into(),
            "--root" => options.root = value("--root")?.into(),
            "--live" => {
                let v = value("--live")?;
                options.live =
                    Some(Session::parse(&v).ok_or_else(|| format!("--live must be cage or console, not {v:?}"))?);
            }
            "--resume" => options.resume = Some(value("--resume")?.into()),
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    if options.plan.is_some() && options.resume.is_some() {
        return Err("--plan and --resume cannot be used together".to_string());
    }
    Ok(Command::Run(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn options(list: &[&str]) -> Options {
        match parse(args(list)).unwrap() {
            Command::Run(o) => o,
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn dry_run_and_plan() {
        let o = options(&["--dry-run", "--plan", "p.json"]);
        assert!(o.dry_run);
        assert_eq!(o.plan, Some(PathBuf::from("p.json")));
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse(args(&["--version"])), Ok(Command::Version));
    }

    #[test]
    fn missing_value_names_the_flag() {
        assert!(parse(args(&["--plan"])).unwrap_err().contains("--plan"));
    }

    #[test]
    fn an_option_is_not_a_value() {
        assert!(parse(args(&["--plan", "--dry-run"])).unwrap_err().contains("--plan"));
        assert!(parse(args(&["--lang", "--root", "/r"])).unwrap_err().contains("--lang"));
        assert!(options(&["--plan", "p.json", "--dry-run"]).dry_run);
    }

    #[test]
    fn unknown_flag_is_named() {
        assert!(parse(args(&["--x"])).unwrap_err().contains("--x"));
    }

    #[test]
    fn defaults() {
        let o = options(&[]);
        assert!(!o.dry_run && !o.experimental_install);
        assert_eq!((o.plan, o.export_plan, o.lang), (None, None, None));
        assert_eq!(o.flux_dir, PathBuf::from("/usr/share/flux-iso/flux"));
        assert_eq!(o.root, PathBuf::from("/"));
        assert_eq!(o.firstboot_dir, PathBuf::from("/usr/share/flux-iso/firstboot"));
    }

    #[test]
    fn live_and_resume() {
        assert_eq!(options(&["--live", "cage"]).live, Some(Session::Cage));
        assert_eq!(options(&["--live", "console"]).live, Some(Session::Console));
        assert!(parse(args(&["--live", "x"])).unwrap_err().contains("--live"));
        assert_eq!(options(&["--resume", "r.json"]).resume, Some(PathBuf::from("r.json")));
        assert!(parse(args(&["--plan", "p", "--resume", "r"])).is_err());
        assert_eq!((options(&[]).live, options(&[]).resume), (None, None));
    }

    #[test]
    fn other_options() {
        let o = options(&[
            "--export-plan",
            "e.json",
            "--lang",
            "es",
            "--experimental-install",
            "--flux-dir",
            "/f",
            "--root",
            "/r",
            "--firstboot-dir",
            "/fb",
        ]);
        assert_eq!(o.firstboot_dir, PathBuf::from("/fb"));
        assert_eq!(o.export_plan, Some(PathBuf::from("e.json")));
        assert_eq!(o.lang.as_deref(), Some("es"));
        assert!(o.experimental_install);
        assert_eq!((o.flux_dir, o.root), (PathBuf::from("/f"), PathBuf::from("/r")));
    }
}
