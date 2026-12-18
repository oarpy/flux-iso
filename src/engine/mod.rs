pub mod exec;
pub mod job;
pub mod layout;
pub mod log;
pub mod steps;
pub mod wifi;

use crate::engine::exec::{Cmd, Exec, Secret};
use crate::engine::job::Job;
use crate::engine::log::Log;
use crate::plan::{Plan, SecretsInput};
use crate::probe::Inventory;
use crate::probe::gpu::{NvidiaSetup, nvidia_setup};
use crate::probe::system::{CpuLevel, CpuVendor};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub const TARGET: &str = "/mnt";
pub const LUKS_ROOT: &str = "flux-root";
pub const LUKS_HOME: &str = "flux-home";
pub const CRYPTTAB_HOME: &str = "home";
pub const HOME_KEYFILE: &str = "/etc/cryptsetup-keys.d/home.key";
pub const ESP_MIB: u64 = 1024;
pub const BTRFS_OPTS: &str = "noatime,compress=zstd";
pub const INSTALLED_LOG: &str = "/var/log/flux-iso/install.log";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Preflight,
    Partition,
    Encrypt,
    Format,
    Mount,
    Repositories,
    Packages,
    Fstab,
    System,
    Users,
    Bootloader,
    Keyboard,
    Flux,
    Finalize,
}

impl Step {
    pub const ALL: [Step; 14] = [
        Step::Preflight,
        Step::Partition,
        Step::Encrypt,
        Step::Format,
        Step::Mount,
        Step::Repositories,
        Step::Packages,
        Step::Fstab,
        Step::System,
        Step::Users,
        Step::Bootloader,
        Step::Keyboard,
        Step::Flux,
        Step::Finalize,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Step::Preflight => "preflight",
            Step::Partition => "partition",
            Step::Encrypt => "encrypt",
            Step::Format => "format",
            Step::Mount => "mount",
            Step::Repositories => "repositories",
            Step::Packages => "packages",
            Step::Fstab => "fstab",
            Step::System => "system",
            Step::Users => "users",
            Step::Bootloader => "bootloader",
            Step::Keyboard => "keyboard",
            Step::Flux => "flux",
            Step::Finalize => "finalize",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Relative duration, for the progress bar.
    pub fn weight(self) -> u32 {
        match self {
            Step::Packages => 6,
            Step::Repositories => 2,
            _ => 1,
        }
    }
}

/// What the live system looks like, probed once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub root: bool,
    pub live_iso: bool,
    pub uefi: bool,
    pub online: bool,
    /// The `PATH` used to look for the required commands.
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct Ctx {
    pub plan: Plan,
    pub cpu_level: CpuLevel,
    pub cpu_vendor: CpuVendor,
    pub nvidia: NvidiaSetup,
    pub flux_dir: PathBuf,
    pub firstboot_dir: PathBuf,
    pub facts: Facts,
    /// What the plan was validated against; `Ctx::new` always sets it.
    pub inventory: Option<Inventory>,
    /// PARTUUIDs erased by earlier runs of this session (a Retry wipes the disks again, but the old system's firmware
    /// entries still name these).
    pub erased_partuuids: Vec<String>,
}

impl Ctx {
    pub fn new(plan: Plan, inv: &Inventory, flux_dir: PathBuf, firstboot_dir: PathBuf, facts: Facts) -> Ctx {
        let nvidia = nvidia_setup(plan.distro, &inv.nvidia);
        Ctx {
            plan,
            cpu_level: inv.cpu_level,
            cpu_vendor: inv.cpu_vendor,
            nvidia,
            flux_dir,
            firstboot_dir,
            facts,
            inventory: Some(inv.clone()),
            erased_partuuids: vec![],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Secrets {
    pub password: Secret,
    pub passphrase: Option<Secret>,
}

impl Secrets {
    pub fn from_input(plan: &Plan, s: &SecretsInput) -> Secrets {
        Secrets {
            password: Secret::new(s.password.clone()),
            passphrase: plan.encrypt.then(|| Secret::new(s.passphrase.clone())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub step: Step,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Started(Step),
    Line(String),
    Finished(Step, Duration),
    /// Every PARTUUID erased so far, earlier runs included; sent once partitioning ends, so a Retry keeps them.
    Erased(Vec<String>),
    Failed(Failure),
    Done(Duration),
}

fn send(tx: Option<&Sender<Progress>>, p: Progress) {
    if let Some(tx) = tx {
        let _ = tx.send(p);
    }
}

/// Undoes what this run did and nothing else: unmounts the target if this run mounted it, then closes the LUKS
/// volumes this run opened (last opened first); errors are only logged.
fn cleanup(job: &mut Job) {
    job.note("Cleaning up after the failure.");
    let sim = job.sim();
    if job.mounted
        && (sim || job.read("/proc/mounts").is_some_and(|m| m.contains(&format!(" {TARGET} "))))
        && let Err(e) = job.run("umount", &["-R", TARGET])
    {
        job.note(&format!("cleanup: {}", e.0));
    }
    for name in job.opened.clone().into_iter().rev() {
        if (sim || job.exists(&format!("/dev/mapper/{name}")))
            && let Err(e) = job.run("cryptsetup", &["close", name])
        {
            job.note(&format!("cleanup: {}", e.0));
        }
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string())
}

pub fn run(
    ctx: &Ctx,
    secrets: &Secrets,
    exec: &mut dyn Exec,
    log: &Log,
    tx: Option<&Sender<Progress>>,
) -> Result<(), Failure> {
    let total = Instant::now();
    let mut job = Job::new(ctx, secrets, exec, log);
    for step in Step::ALL {
        log.line(&format!("== [{}/{}] {} ==", step.index() + 1, Step::ALL.len(), step.id()));
        send(tx, Progress::Started(step));
        let started = Instant::now();
        // A panic is a failed step like any other: the machine still gets cleaned up and the screen still told.
        let result = catch_unwind(AssertUnwindSafe(|| steps::step_fn(step)(&mut job)))
            .unwrap_or_else(|p| Err(job::StepError(format!("the installer panicked: {}", panic_text(p.as_ref())))));
        if step == Step::Partition {
            send(tx, Progress::Erased(job.erased_partuuids.clone()));
        }
        match result {
            Ok(()) => send(tx, Progress::Finished(step, started.elapsed())),
            Err(e) => {
                log.line(&format!("Step {} failed: {}", step.id(), e.0));
                if catch_unwind(AssertUnwindSafe(|| cleanup(&mut job))).is_err() {
                    log.line("cleanup panicked");
                }
                let failure = Failure { step, error: e.0 };
                send(tx, Progress::Failed(failure.clone()));
                return Err(failure);
            }
        }
    }
    send(tx, Progress::Done(total.elapsed()));
    Ok(())
}

/// Unmounts the new system and closes its LUKS volumes. A successful run leaves them for the final screen, which
/// can still install Flux into the new system; this runs once that screen is left.
pub fn release(plan: &Plan, exec: &mut dyn Exec, log: &Log) -> Result<(), String> {
    let mut run = |program: &str, args: &[&str]| exec.run(&Cmd::new(program, args), log).map_err(|e| e.to_string());
    run("umount", &["-R", TARGET])?;
    if plan.encrypt {
        if plan.home_disk.is_some() {
            run("cryptsetup", &["close", LUKS_HOME])?;
        }
        run("cryptsetup", &["close", LUKS_ROOT])?;
    }
    Ok(())
}

/// Runs the engine on its own thread, reporting through the returned channel.
pub fn spawn(ctx: Ctx, secrets: Secrets, mut exec: Box<dyn Exec>, log: Log) -> Receiver<Progress> {
    let (tx, rx) = channel();
    let line_tx = tx.clone();
    log.on_line(move |l| {
        let _ = line_tx.send(Progress::Line(l.to_string()));
    });
    std::thread::spawn(move || {
        let _ = run(&ctx, &secrets, exec.as_mut(), &log, Some(&tx));
    });
    rx
}

/// The pure "what would this plan do" layer: the engine over a `SimExec`, returning its transcript. A successful
/// run ends with the [`release`] of the final screen.
pub fn simulate(
    ctx: &Ctx,
    secrets: &Secrets,
    sim_root: &Path,
    outputs: HashMap<String, String>,
) -> (Result<(), Failure>, String) {
    let mut exec = exec::SimExec::new(sim_root).with_outputs(outputs);
    let log = Log::memory_as(Path::new(INSTALLED_LOG));
    let result = run(ctx, secrets, &mut exec, &log, None)
        .and_then(|()| release(&ctx.plan, &mut exec, &log).map_err(|error| Failure { step: Step::Finalize, error }));
    (result, exec.transcript())
}
