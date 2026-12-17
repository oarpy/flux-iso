use crate::engine::exec::HIDDEN;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The shortest secret worth searching for in the log.
pub const MIN_REDACTED: usize = 4;

type Callback = Box<dyn Fn(&str) + Send + Sync>;

struct Inner {
    file: Option<File>,
    path: Option<PathBuf>,
    memory: String,
    callbacks: Vec<Callback>,
    /// Secret values replaced by `<oculta>` in every line, for the file and the callbacks alike.
    redactions: Vec<String>,
}

/// The install log: a 0600 file (or memory) plus live line callbacks.
#[derive(Clone)]
pub struct Log(Arc<Mutex<Inner>>);

impl Log {
    fn from(inner: Inner) -> Log {
        Log(Arc::new(Mutex::new(inner)))
    }

    pub fn create(path: &Path) -> io::Result<Log> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
        Ok(Log::from(Inner {
            file: Some(file),
            path: Some(path.to_path_buf()),
            memory: String::new(),
            callbacks: vec![],
            redactions: vec![],
        }))
    }

    pub fn memory() -> Log {
        Log::from(Inner { file: None, path: None, memory: String::new(), callbacks: vec![], redactions: vec![] })
    }

    pub fn memory_as(path: &Path) -> Log {
        Log::from(Inner {
            file: None,
            path: Some(path.to_path_buf()),
            memory: String::new(),
            callbacks: vec![],
            redactions: vec![],
        })
    }

    pub fn on_line(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        self.0.lock().unwrap().callbacks.push(Box::new(f));
    }

    /// From now on every line has these values replaced by `<oculta>` before it is written or shown. Values under
    /// [`MIN_REDACTED`] characters are ignored: replacing "a" would wreck the log and give the secret away (secrets
    /// only reach children on stdin, so this is defense in depth; longer ones go first so a secret containing another is hidden whole).
    pub fn redact(&self, values: impl IntoIterator<Item = String>) {
        let mut inner = self.0.lock().unwrap();
        inner.redactions.extend(values.into_iter().filter(|v| v.chars().count() >= MIN_REDACTED));
        inner.redactions.sort_by_key(|v| std::cmp::Reverse(v.len()));
        inner.redactions.dedup();
    }

    pub fn line(&self, text: &str) {
        let mut inner = self.0.lock().unwrap();
        for l in text.split('\n') {
            let hidden;
            let l = if inner.redactions.iter().any(|v| l.contains(v.as_str())) {
                hidden = inner.redactions.iter().fold(l.to_string(), |acc, v| acc.replace(v.as_str(), HIDDEN));
                hidden.as_str()
            } else {
                l
            };
            if let Some(file) = inner.file.as_mut() {
                let _ = writeln!(file, "{l}");
            } else {
                inner.memory.push_str(l);
                inner.memory.push('\n');
            }
            for cb in &inner.callbacks {
                cb(l);
            }
        }
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.0.lock().unwrap().path.clone()
    }

    pub fn text(&self) -> String {
        let inner = self.0.lock().unwrap();
        match (&inner.file, &inner.path) {
            (Some(_), Some(p)) => {
                let mut s = String::new();
                if let Ok(mut f) = File::open(p) {
                    let _ = f.read_to_string(&mut s);
                }
                s
            }
            _ => inner.memory.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[test]
    fn create_is_0600_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b/install.log");
        let log = Log::create(&p).unwrap();
        log.line("hello");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(log.text(), "hello\n");
        assert_eq!(log.path(), Some(p));
    }

    #[test]
    fn on_line_gets_each_line() {
        let log = Log::memory();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        log.on_line(move |l| s.lock().unwrap().push(l.to_string()));
        log.line("a\nb");
        assert_eq!(*seen.lock().unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn redacted_values_never_reach_the_file_or_the_callbacks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("install.log");
        let log = Log::create(&p).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        log.on_line(move |l| s.lock().unwrap().push(l.to_string()));
        log.redact(["hunter22".to_string(), String::new(), "hunter22x".to_string()]);
        log.line("passwd: hunter22x and hunter22\nplain");
        assert_eq!(*seen.lock().unwrap(), vec!["passwd: <oculta> and <oculta>", "plain"]);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("hunter22") && text.contains("<oculta>"));
    }

    #[test]
    fn short_secrets_leave_the_log_unchanged() {
        let log = Log::memory();
        log.redact(["a".to_string(), "abc".to_string()]);
        log.line("pacstrap abc");
        assert_eq!(log.text(), "pacstrap abc\n");
    }

    #[test]
    fn memory_as_reports_path() {
        let log = Log::memory_as(Path::new("/var/log/x.log"));
        assert_eq!(log.path(), Some("/var/log/x.log".into()));
        assert_eq!(Log::memory().path(), None);
    }
}
