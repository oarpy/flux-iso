//! The 14 steps. Each is a function over a `Job`.

pub mod base;
pub mod boot;
pub mod finalize;
pub mod flux;
pub mod keyboard;
pub mod preflight;
pub mod storage;
pub mod system;

use crate::engine::Step;
use crate::engine::job::{Job, StepResult};

pub fn step_fn(step: Step) -> fn(&mut Job) -> StepResult {
    match step {
        Step::Preflight => preflight::run,
        Step::Partition => storage::partition,
        Step::Encrypt => storage::encrypt,
        Step::Format => storage::format,
        Step::Mount => storage::mount,
        Step::Repositories => base::repositories,
        Step::Packages => base::packages_step,
        Step::Fstab => base::fstab,
        Step::System => system::system,
        Step::Users => system::users,
        Step::Bootloader => boot::bootloader,
        Step::Keyboard => keyboard::keyboard,
        Step::Flux => flux::flux,
        Step::Finalize => finalize::run,
    }
}
