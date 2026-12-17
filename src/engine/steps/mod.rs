//! The 14 steps. Each is a function over a `Job`.

pub mod finalize;
pub mod preflight;
pub mod storage;

use crate::engine::Step;
use crate::engine::job::{Job, StepResult};

macro_rules! pending {
    ($name:ident, $id:expr) => {
        fn $name(job: &mut Job) -> StepResult {
            job.note(concat!($id, ": not built yet"));
            Ok(())
        }
    };
}

pending!(pending_repositories, "repositories");
pending!(pending_packages, "packages");
pending!(pending_fstab, "fstab");
pending!(pending_system, "system");
pending!(pending_users, "users");
pending!(pending_bootloader, "bootloader");
pending!(pending_keyboard, "keyboard");
pending!(pending_flux, "flux");

pub fn step_fn(step: Step) -> fn(&mut Job) -> StepResult {
    match step {
        Step::Preflight => preflight::run,
        Step::Partition => storage::partition,
        Step::Encrypt => storage::encrypt,
        Step::Format => storage::format,
        Step::Mount => storage::mount,
        Step::Repositories => pending_repositories,
        Step::Packages => pending_packages,
        Step::Fstab => pending_fstab,
        Step::System => pending_system,
        Step::Users => pending_users,
        Step::Bootloader => pending_bootloader,
        Step::Keyboard => pending_keyboard,
        Step::Flux => pending_flux,
        Step::Finalize => finalize::run,
    }
}
