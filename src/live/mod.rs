//! The live ISO session: marker files for the launcher, and the resume file for a relaunch.

pub mod keymap;
pub mod wifi;

use crate::plan::{Draft, PlanError, StepId};
use crate::probe::{Runner, SystemRunner};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const RUN_DIR: &str = "/run/flux-iso";
/// Exit code that asks the launcher to start the installer again (cage must restart with a new keyboard layout).
pub const EXIT_RELAUNCH: u8 = 75;
pub const READY_FILE: &str = "ready";
pub const SCREEN_FILE: &str = "screen";
pub const RESUME_FILE: &str = "resume.json";
pub const XKB_FILE: &str = "xkb.env";

/// What the installer runs inside: a cage window or the Linux console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Cage,
    Console,
}

impl Session {
    pub fn parse(s: &str) -> Option<Session> {
        match s {
            "cage" => Some(Session::Cage),
            "console" => Some(Session::Console),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Session::Cage => "cage",
            Session::Console => "console",
        }
    }
}

/// Reads one environment variable.
pub type EnvFn = Box<dyn Fn(&str) -> Option<String>>;

/// The side effects that only make sense on the live ISO.
pub struct Live {
    pub session: Session,
    pub root: PathBuf,
    pub run_dir: PathBuf,
    pub runner: Box<dyn Runner>,
    pub pause: fn(Duration),
    /// Where the `XKB_DEFAULT_*` of the running session come from (the process environment on the ISO).
    pub env: EnvFn,
}

impl Live {
    pub fn new(session: Session, root: PathBuf, run_dir: PathBuf, runner: Box<dyn Runner>) -> Live {
        Live { session, root, run_dir, runner, pause: std::thread::sleep, env: Box::new(|k| std::env::var(k).ok()) }
    }

    /// The real machine: root `/`, the run dir `/run/flux-iso`, real commands. Only `run.rs` calls this.
    pub fn system(session: Session) -> Live {
        Live::new(session, PathBuf::from("/"), PathBuf::from(RUN_DIR), Box::new(SystemRunner))
    }

    /// The first frame is on screen.
    pub fn mark_ready(&self) -> io::Result<()> {
        self.write_marker(READY_FILE, "1\n")
    }

    /// The screen now showing, for the launcher and the smoke test.
    pub fn mark_screen(&self, slug: &str) -> io::Result<()> {
        self.write_marker(SCREEN_FILE, &format!("{slug}\n"))
    }

    fn write_marker(&self, name: &str, text: &str) -> io::Result<()> {
        std::fs::create_dir_all(&self.run_dir)?;
        let tmp = self.run_dir.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.run_dir.join(name))
    }
}

/// Where the wizard was when the installer relaunched. Never holds a secret: passwords are asked again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    pub version: u32,
    pub draft: Draft,
    pub at: StepId,
    pub return_to_summary: bool,
    pub secrets_lost: bool,
}

impl Resume {
    pub fn new(draft: Draft, at: StepId, return_to_summary: bool, secrets_lost: bool) -> Resume {
        Resume { version: 1, draft, at, return_to_summary, secrets_lost }
    }

    /// Writes the file with mode 0600, set at creation.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(serde_json::to_string_pretty(self).expect("resume serializes").as_bytes())?;
        f.write_all(b"\n")
    }

    pub fn load(path: &Path) -> Result<Resume, PlanError> {
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let text = std::fs::read_to_string(path)?;
        let v: VersionOnly = serde_json::from_str(&text).map_err(|e| PlanError::Json(e.to_string()))?;
        if v.version != 1 {
            return Err(PlanError::Version(v.version));
        }
        serde_json::from_str(&text).map_err(|e| PlanError::Json(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn live(dir: &Path) -> Live {
        Live::new(Session::Console, dir.to_path_buf(), dir.join("run"), Box::new(SystemRunner))
    }

    #[test]
    fn session_parses_and_names() {
        assert_eq!(Session::parse("cage"), Some(Session::Cage));
        assert_eq!(Session::parse("console"), Some(Session::Console));
        assert_eq!(Session::parse("x"), None);
        assert_eq!(Session::Cage.as_str(), "cage");
        assert_eq!(Session::Console.as_str(), "console");
    }

    #[test]
    fn mark_ready_creates_the_run_dir() {
        let t = tempfile::tempdir().unwrap();
        live(t.path()).mark_ready().unwrap();
        assert_eq!(std::fs::read_to_string(t.path().join("run/ready")).unwrap(), "1\n");
    }

    #[test]
    fn mark_screen_keeps_the_last() {
        let t = tempfile::tempdir().unwrap();
        let l = live(t.path());
        l.mark_screen("step-disk").unwrap();
        l.mark_screen("summary").unwrap();
        assert_eq!(std::fs::read_to_string(t.path().join("run/screen")).unwrap(), "summary\n");
    }

    #[test]
    fn resume_round_trips_with_mode_0600() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("resume.json");
        let r = Resume::new(Draft::default(), StepId::Timezone, true, false);
        r.save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"at\": \"timezone\""), "{text}");
        assert!(!text.contains("password"), "{text}");
        assert_eq!(Resume::load(&path).unwrap(), r);
    }

    #[test]
    fn resume_version_is_checked() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("resume.json");
        std::fs::write(&path, r#"{"version": 2}"#).unwrap();
        assert!(matches!(Resume::load(&path), Err(PlanError::Version(2))));
    }
}
