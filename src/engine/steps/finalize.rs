//! Last step: keep the log, unmount, close LUKS.

use crate::engine::job::{Job, StepResult};
use crate::engine::{INSTALLED_LOG, LUKS_HOME, LUKS_ROOT, TARGET};

pub fn run(job: &mut Job) -> StepResult {
    match job.log.path() {
        Some(path) => {
            let dest = format!("{TARGET}{INSTALLED_LOG}");
            if let Err(e) = job.run("install", &["-D", "-m", "0600", &path.to_string_lossy(), &dest]) {
                job.note(&format!("warning: could not copy the log to the new system: {}", e.0));
            }
        }
        None => job.note("no log file to copy"),
    }
    job.run("umount", &["-R", TARGET])?;
    job.mounted = false;
    if job.ctx.plan.encrypt {
        if job.ctx.plan.home_disk.is_some() {
            job.run("cryptsetup", &["close", LUKS_HOME])?;
            job.opened.retain(|n| *n != LUKS_HOME);
        }
        job.run("cryptsetup", &["close", LUKS_ROOT])?;
        job.opened.retain(|n| *n != LUKS_ROOT);
    }
    Ok(())
}
