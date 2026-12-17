//! Whether this run may change the system.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimReason {
    DryRunFlag,
    NotRoot,
    NotLiveIso,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Real,
    Simulation(SimReason),
}

/// Real only as root on the live ISO without `--dry-run`; else the first failing condition
pub fn detect(dry_run: bool, euid: u32, archiso_marker: &Path) -> Mode {
    if dry_run {
        Mode::Simulation(SimReason::DryRunFlag)
    } else if euid != 0 {
        Mode::Simulation(SimReason::NotRoot)
    } else if !archiso_marker.exists() {
        Mode::Simulation(SimReason::NotLiveIso)
    } else {
        Mode::Real
    }
}

/// The effective uid, from `/proc/self/status`; non-root (`u32::MAX`) when unreadable
pub fn current_euid() -> u32 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| parse_euid(&s)).unwrap_or(u32::MAX)
}

fn parse_euid(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_order() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path();
        let missing = dir.path().join("nope");
        assert_eq!(detect(true, 0, existing), Mode::Simulation(SimReason::DryRunFlag));
        assert_eq!(detect(false, 1000, existing), Mode::Simulation(SimReason::NotRoot));
        assert_eq!(detect(false, 0, &missing), Mode::Simulation(SimReason::NotLiveIso));
        assert_eq!(detect(false, 0, existing), Mode::Real);
    }

    #[test]
    fn euid_parses_uid_line() {
        assert_eq!(parse_euid("Name:\tx\nUid:\t1000\t1001\t1000\t1000\n"), Some(1001));
        assert_eq!(parse_euid("nothing"), None);
    }
}
