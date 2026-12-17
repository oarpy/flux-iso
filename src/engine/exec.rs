use crate::engine::log::Log;
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const HIDDEN: &str = "<oculta>";

/// A value that never renders: `Debug` and `Display` print `<oculta>`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

#[derive(Clone, Debug)]
pub enum Part {
    Text(String),
    Secret(Secret),
}

#[derive(Clone, Debug)]
pub struct FileBody(pub Vec<Part>);

impl FileBody {
    pub fn text(s: impl Into<String>) -> FileBody {
        FileBody(vec![Part::Text(s.into())])
    }

    pub fn redacted(&self) -> String {
        self.0
            .iter()
            .map(|p| match p {
                Part::Text(t) => t.as_str(),
                Part::Secret(_) => HIDDEN,
            })
            .collect()
    }

    pub fn expose(&self) -> String {
        self.0
            .iter()
            .map(|p| match p {
                Part::Text(t) => t.as_str(),
                Part::Secret(s) => s.expose(),
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<Secret>,
}

fn quote(arg: &str) -> String {
    let plain = !arg.is_empty() && arg.chars().all(|c| c.is_ascii_alphanumeric() || "_./=:,+@%-".contains(c));
    if plain { arg.to_string() } else { format!("'{}'", arg.replace('\'', "'\\''")) }
}

impl Cmd {
    pub fn new(program: &str, args: &[&str]) -> Cmd {
        Cmd { program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), stdin: None }
    }

    pub fn stdin(mut self, s: Secret) -> Cmd {
        self.stdin = Some(s);
        self
    }

    /// Display without the stdin suffix; key for canned outputs.
    pub fn key(&self) -> String {
        let mut parts = vec![quote(&self.program)];
        parts.extend(self.args.iter().map(|a| quote(a)));
        parts.join(" ")
    }

    pub fn display(&self) -> String {
        match self.stdin {
            Some(_) => format!("{} < {HIDDEN}", self.key()),
            None => self.key(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecMode {
    Real,
    Simulation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    Spawn { cmd: String, error: String },
    Failed { cmd: String, code: Option<i32> },
    Io { path: PathBuf, error: String },
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::Spawn { cmd, error } => write!(f, "could not run `{cmd}`: {error}"),
            ExecError::Failed { cmd, code: Some(c) } => write!(f, "`{cmd}` failed with exit code {c}"),
            ExecError::Failed { cmd, code: None } => write!(f, "`{cmd}` was terminated by a signal"),
            ExecError::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for ExecError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Run(String),
    Query(String),
    Write { path: PathBuf, mode: u32, content: String },
}

impl Record {
    pub fn render(&self) -> String {
        match self {
            Record::Run(c) => format!("$ {c}"),
            Record::Query(c) => format!("? {c}"),
            Record::Write { path, mode, content } => {
                let mut s = format!("> {} ({:04o})", path.display(), mode);
                for l in content.lines() {
                    s.push_str("\n    | ");
                    s.push_str(l);
                }
                s
            }
        }
    }
}

pub trait Exec: Send {
    fn mode(&self) -> ExecMode;
    /// Changes the system.
    fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError>;
    /// Read-only query returning stdout.
    fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError>;
    fn write_file(&mut self, path: &Path, mode: u32, body: &FileBody, log: &Log) -> Result<(), ExecError>;
    fn read(&self, path: &Path) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    /// Where the link `path` points (the device behind a `/dev/disk/by-id` link); `None` when it cannot be followed.
    fn resolve(&self, path: &Path) -> Option<PathBuf>;
}

pub struct RealExec;

/// Reads raw bytes to EOF, decoding each line lossily, so the pipe is always drained.
fn read_lines(pipe: impl std::io::Read, mut f: impl FnMut(&str)) {
    let mut reader = BufReader::new(pipe);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if buf.last() == Some(&b'\n') {
                    buf.pop();
                }
                f(&String::from_utf8_lossy(&buf));
            }
        }
    }
}

impl RealExec {
    fn spawn(cmd: &Cmd, log: &Log, capture: bool) -> Result<String, ExecError> {
        let shown = cmd.display();
        let spawn_err = |e: std::io::Error| ExecError::Spawn { cmd: shown.clone(), error: e.to_string() };
        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .stdin(if cmd.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(spawn_err)?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let (collected, stdin_err) = std::thread::scope(|s| {
            let writer = s.spawn(|| match (&cmd.stdin, stdin) {
                (Some(secret), Some(mut pipe)) => pipe.write_all(secret.expose().as_bytes()).err().map(|e| e.kind()),
                _ => None,
            });
            let out = s.spawn(|| {
                let mut all = String::new();
                read_lines(stdout, |l| {
                    if capture {
                        all.push_str(l);
                        all.push('\n');
                    } else {
                        log.line(l);
                    }
                });
                all
            });
            s.spawn(|| read_lines(stderr, |l| log.line(l)));
            (out.join().unwrap_or_default(), writer.join().unwrap_or(None))
        });
        let status = child.wait().map_err(spawn_err)?;
        if let Some(kind) = stdin_err {
            return Err(ExecError::Spawn { cmd: shown, error: format!("could not write to its stdin ({kind})") });
        }
        if status.success() { Ok(collected) } else { Err(ExecError::Failed { cmd: shown, code: status.code() }) }
    }
}

impl Exec for RealExec {
    fn mode(&self) -> ExecMode {
        ExecMode::Real
    }

    fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError> {
        log.line(&format!("$ {}", cmd.display()));
        RealExec::spawn(cmd, log, false).map(|_| ())
    }

    fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError> {
        log.line(&format!("? {}", cmd.display()));
        RealExec::spawn(cmd, log, true)
    }

    fn write_file(&mut self, path: &Path, mode: u32, body: &FileBody, log: &Log) -> Result<(), ExecError> {
        let io = |e: std::io::Error| ExecError::Io { path: path.to_path_buf(), error: e.to_string() };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut f =
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(path).map_err(io)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(io)?;
        f.write_all(body.expose().as_bytes()).map_err(io)?;
        log.line(&format!("> {} ({:04o})", path.display(), mode));
        Ok(())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok()
    }
}

pub struct SimExec {
    root: PathBuf,
    outputs: HashMap<String, String>,
    delay: Duration,
    fail_prefix: Option<String>,
    records: Vec<Record>,
}

impl SimExec {
    pub fn new(root: &Path) -> SimExec {
        SimExec {
            root: root.to_path_buf(),
            outputs: HashMap::new(),
            delay: Duration::ZERO,
            fail_prefix: None,
            records: vec![],
        }
    }

    pub fn with_outputs(mut self, outputs: HashMap<String, String>) -> SimExec {
        self.outputs = outputs;
        self
    }

    pub fn with_delay(mut self, delay: Duration) -> SimExec {
        self.delay = delay;
        self
    }

    pub fn fail_on(mut self, prefix: &str) -> SimExec {
        self.fail_prefix = Some(prefix.to_string());
        self
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn transcript(&self) -> String {
        self.records.iter().map(Record::render).collect::<Vec<_>>().join("\n")
    }

    fn push(&mut self, rec: Record, log: &Log) {
        log.line(&rec.render());
        self.records.push(rec);
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
    }

    fn under_root(&self, path: &Path) -> PathBuf {
        self.root.join(path.strip_prefix("/").unwrap_or(path))
    }
}

impl Exec for SimExec {
    fn mode(&self) -> ExecMode {
        ExecMode::Simulation
    }

    fn run(&mut self, cmd: &Cmd, log: &Log) -> Result<(), ExecError> {
        let shown = cmd.display();
        self.push(Record::Run(shown.clone()), log);
        match &self.fail_prefix {
            Some(p) if shown.starts_with(p.as_str()) => Err(ExecError::Failed { cmd: shown, code: Some(1) }),
            _ => Ok(()),
        }
    }

    fn output(&mut self, cmd: &Cmd, log: &Log) -> Result<String, ExecError> {
        self.push(Record::Query(cmd.display()), log);
        if let Some(v) = self.outputs.get(&cmd.key()) {
            return Ok(v.clone());
        }
        Ok(match cmd.program.as_str() {
            "blkid" => {
                let dev = cmd.args.last().map(Path::new).and_then(|p| p.file_name()).unwrap_or_default();
                format!("SIMULATED-UUID-{}", dev.to_string_lossy())
            }
            "genfstab" => "# simulated: genfstab -U /mnt\n".to_string(),
            _ => String::new(),
        })
    }

    fn write_file(&mut self, path: &Path, mode: u32, body: &FileBody, log: &Log) -> Result<(), ExecError> {
        self.push(Record::Write { path: path.to_path_buf(), mode, content: body.redacted() }, log);
        Ok(())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(self.under_root(path)).ok()
    }

    fn exists(&self, path: &Path) -> bool {
        self.under_root(path).exists()
    }

    /// One level of link under the root, resolved lexically (the fixture's links point at devices it lacks).
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let inside = self.under_root(path);
        match std::fs::read_link(&inside) {
            Ok(target) => Some(crate::probe::disks::resolve(path.parent()?, &target)),
            Err(_) => inside.exists().then(|| path.to_path_buf()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::log::Log;
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    #[test]
    fn secret_never_prints() {
        assert_eq!(format!("{:?} {}", Secret::new("hunter2"), Secret::new("hunter2")), "<oculta> <oculta>");
    }

    #[test]
    fn display_rules() {
        let c = Cmd::new("cryptsetup", &["open", "--key-file=-", "/dev/x", "flux-root"]).stdin(Secret::new("pw"));
        assert_eq!(c.display(), "cryptsetup open --key-file=- /dev/x flux-root < <oculta>");
        assert_eq!(c.key(), "cryptsetup open --key-file=- /dev/x flux-root");
        assert_eq!(
            Cmd::new("efibootmgr", &["--loader", "\\EFI\\GRUB\\grubx64.efi"]).display(),
            "efibootmgr --loader '\\EFI\\GRUB\\grubx64.efi'"
        );
        assert_eq!(Cmd::new("echo", &["it's"]).display(), "echo 'it'\\''s'");
    }

    fn body() -> FileBody {
        FileBody(vec![Part::Text("psk=".into()), Part::Secret(Secret::new("k3y")), Part::Text("\n".into())])
    }

    #[test]
    fn sim_transcript() {
        let log = Log::memory();
        let mut sim = SimExec::new(Path::new("/nonexistent"));
        sim.run(&Cmd::new("wipefs", &["--all", "/dev/x"]), &log).unwrap();
        let out =
            sim.output(&Cmd::new("blkid", &["-s", "UUID", "-o", "value", "/dev/disk/by-id/a-part2"]), &log).unwrap();
        assert_eq!(out, "SIMULATED-UUID-a-part2");
        sim.write_file(Path::new("/mnt/etc/x"), 0o600, &body(), &log).unwrap();
        assert_eq!(
            sim.transcript(),
            "$ wipefs --all /dev/x\n? blkid -s UUID -o value /dev/disk/by-id/a-part2\n> /mnt/etc/x (0600)\n    | psk=<oculta>"
        );
        assert!(!log.text().contains("k3y"));
        assert_eq!(sim.mode(), ExecMode::Simulation);
    }

    #[test]
    fn sim_outputs_fail_and_read() {
        let log = Log::memory();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("etc")).unwrap();
        std::fs::write(dir.path().join("etc/pacman.conf"), "conf").unwrap();
        let c = Cmd::new("genfstab", &["-U", "/mnt"]);
        let mut sim =
            SimExec::new(dir.path()).with_outputs(HashMap::from([(c.key(), "custom".to_string())])).fail_on("pacstrap");
        assert_eq!(sim.output(&c, &log).unwrap(), "custom");
        let err = sim.run(&Cmd::new("pacstrap", &["/mnt", "base"]), &log).unwrap_err();
        assert!(matches!(err, ExecError::Failed { code: Some(1), .. }));
        assert_eq!(sim.records().len(), 2);
        assert_eq!(sim.read(Path::new("/etc/pacman.conf")).as_deref(), Some("conf"));
        assert!(!sim.exists(Path::new("/nope")));
        let mut d = SimExec::new(dir.path());
        assert_eq!(d.output(&c, &log).unwrap(), "# simulated: genfstab -U /mnt\n");
        assert_eq!(d.output(&Cmd::new("lsblk", &[]), &log).unwrap(), "");
    }

    #[test]
    fn real_stdin_and_failure() {
        let log = Log::memory();
        let mut r = RealExec;
        r.run(&Cmd::new("sh", &["-c", "read x; test \"$x\" = hunter2"]).stdin(Secret::new("hunter2\n")), &log).unwrap();
        let err = r.run(&Cmd::new("sh", &["-c", "echo out; echo err >&2; exit 3"]), &log).unwrap_err();
        assert!(matches!(err, ExecError::Failed { code: Some(3), .. }));
        assert!(log.text().contains("out") && log.text().contains("err"));
        let log = Log::memory();
        let err = r.run(&Cmd::new("sh", &["-c", "exit 1"]).stdin(Secret::new("hunter2")), &log).unwrap_err();
        let s = err.to_string();
        assert!(s.contains("<oculta>") && !s.contains("hunter2"));
        assert!(!log.text().contains("hunter2"));
        assert_eq!(r.output(&Cmd::new("sh", &["-c", "echo hi"]), &log).unwrap(), "hi\n");
    }

    #[test]
    fn real_drains_invalid_utf8() {
        let log = Log::memory();
        let out = RealExec.output(&Cmd::new("sh", &["-c", "printf 'a\\377b\\nc\\n'"]), &log).unwrap();
        assert_eq!(out, "a\u{fffd}b\nc\n");
        RealExec.run(&Cmd::new("sh", &["-c", "printf 'x\\377\\n'; echo after >&2; echo more"]), &log).unwrap();
        assert!(log.text().contains("after") && log.text().contains("more"));
    }

    #[test]
    fn real_lost_stdin_secret_is_an_error() {
        let log = Log::memory();
        let secret = "s3cr3t".repeat(100_000);
        let cmd = Cmd::new("sh", &["-c", "exec 0<&-; sleep 0.1"]).stdin(Secret::new(secret));
        let err = RealExec.run(&cmd, &log).unwrap_err();
        assert!(!err.to_string().contains("s3cr3t") && !log.text().contains("s3cr3t"));
    }

    #[test]
    fn resolve_follows_disk_links() {
        let dir = tempfile::tempdir().unwrap();
        let ids = dir.path().join("dev/disk/by-id");
        std::fs::create_dir_all(&ids).unwrap();
        std::os::unix::fs::symlink("../../sda", ids.join("ata-X")).unwrap();
        std::fs::write(ids.join("plain"), "").unwrap();
        let sim = SimExec::new(dir.path());
        assert_eq!(sim.resolve(Path::new("/dev/disk/by-id/ata-X")), Some(PathBuf::from("/dev/sda")));
        assert_eq!(sim.resolve(Path::new("/dev/disk/by-id/plain")), Some(PathBuf::from("/dev/disk/by-id/plain")));
        assert_eq!(sim.resolve(Path::new("/dev/disk/by-id/absent")), None);
        // Real mode follows the link on this machine.
        std::fs::write(dir.path().join("dev/sda"), "").unwrap();
        let real = RealExec.resolve(&ids.join("ata-X")).unwrap();
        assert_eq!(real, std::fs::canonicalize(dir.path().join("dev/sda")).unwrap());
        assert_eq!(RealExec.resolve(&ids.join("absent")), None);
    }

    #[test]
    fn real_write_file() {
        let log = Log::memory();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b/f");
        RealExec.write_file(&p, 0o600, &body(), &log).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "psk=k3y\n");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!log.text().contains("k3y"));
        assert!(RealExec.exists(&p));
        assert_eq!(RealExec.read(&p).as_deref(), Some("psk=k3y\n"));
    }
}
