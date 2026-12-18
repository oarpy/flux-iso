//! Last step: keep the log in the new system. The system stays mounted for the final screen, which can still
//! install Flux into it; [`crate::engine::release`] unmounts it once that screen is left.

use crate::engine::job::{Job, StepResult};
use crate::engine::{INSTALLED_LOG, TARGET};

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
    Ok(())
}
