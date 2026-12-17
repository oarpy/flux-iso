//! What a step sees: the plan context, the exec point and the log.

use crate::engine::exec::{Cmd, Exec, ExecError, ExecMode, FileBody};
use crate::engine::log::Log;
use crate::engine::{Ctx, Secrets, TARGET};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError(pub String);

impl From<ExecError> for StepError {
    fn from(e: ExecError) -> StepError {
        StepError(e.to_string())
    }
}

pub type StepResult = Result<(), StepError>;

pub struct Job<'a> {
    pub ctx: &'a Ctx,
    pub secrets: &'a Secrets,
    pub exec: &'a mut dyn Exec,
    pub log: &'a Log,
    /// PARTUUIDs (lowercase) of the partitions wiped from the plan's disks, earlier runs' included.
    pub erased_partuuids: Vec<String>,
    /// This run mounted the target at `/mnt` (and has not unmounted it since).
    pub mounted: bool,
    /// LUKS mapper names this run opened (and has not closed since), in opening order.
    pub opened: Vec<&'static str>,
}

impl<'a> Job<'a> {
    pub fn new(ctx: &'a Ctx, secrets: &'a Secrets, exec: &'a mut dyn Exec, log: &'a Log) -> Job<'a> {
        Job { ctx, secrets, exec, log, erased_partuuids: ctx.erased_partuuids.clone(), mounted: false, opened: vec![] }
    }

    /// Where the link `path` points, as the executor sees it.
    pub fn resolve(&self, path: &str) -> Option<std::path::PathBuf> {
        self.exec.resolve(Path::new(path))
    }

    pub fn sim(&self) -> bool {
        self.exec.mode() == ExecMode::Simulation
    }

    pub fn run(&mut self, program: &str, args: &[&str]) -> StepResult {
        self.run_cmd(Cmd::new(program, args))
    }

    pub fn run_cmd(&mut self, cmd: Cmd) -> StepResult {
        self.exec.run(&cmd, self.log).map_err(StepError::from)
    }

    /// `arch-chroot /mnt <args>`.
    pub fn chroot(&mut self, args: &[&str]) -> StepResult {
        let mut all = vec![TARGET];
        all.extend_from_slice(args);
        self.run("arch-chroot", &all)
    }

    /// Writes `target_path` inside the new system (under `/mnt`).
    pub fn write(&mut self, target_path: &str, mode: u32, body: FileBody) -> StepResult {
        let path = format!("{TARGET}/{}", target_path.trim_start_matches('/'));
        self.write_live(&path, mode, body)
    }

    /// Writes a path of the live system.
    pub fn write_live(&mut self, path: &str, mode: u32, body: FileBody) -> StepResult {
        self.exec.write_file(Path::new(path), mode, &body, self.log).map_err(StepError::from)
    }

    pub fn output(&mut self, program: &str, args: &[&str]) -> Result<String, StepError> {
        self.exec.output(&Cmd::new(program, args), self.log).map_err(StepError::from)
    }

    pub fn read(&self, path: &str) -> Option<String> {
        self.exec.read(Path::new(path))
    }

    pub fn exists(&self, path: &str) -> bool {
        self.exec.exists(Path::new(path))
    }

    /// The filesystem UUID of `dev`.
    pub fn uuid(&mut self, dev: &str) -> Result<String, StepError> {
        let out = self.output("blkid", &["-s", "UUID", "-o", "value", dev])?;
        let uuid = out.trim();
        if uuid.is_empty() { Err(StepError(format!("no UUID found for {dev}"))) } else { Ok(uuid.to_string()) }
    }

    /// Waits for udev to create `path` (up to about 10 s). Simulation: nothing to wait for.
    pub fn wait_for(&mut self, path: &str) -> StepResult {
        if self.sim() {
            return Ok(());
        }
        for _ in 0..20 {
            if self.exists(path) {
                return Ok(());
            }
            let _ = self.run("udevadm", &["settle", "--timeout=2"]);
            std::thread::sleep(Duration::from_millis(500));
        }
        if self.exists(path) { Ok(()) } else { Err(StepError(format!("{path} did not appear"))) }
    }

    pub fn note(&self, line: &str) {
        self.log.line(line);
    }
}
