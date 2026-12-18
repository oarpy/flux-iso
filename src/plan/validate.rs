//! Checks a [`Plan`] (and the secrets typed beside it) against the machine and the [`Mode`].

use super::{DiskId, Plan, SecretsInput, StepId};
use crate::mode::Mode;
use crate::probe::Inventory;
use crate::probe::disks::{Availability, Disk, Excluded, InUse};

pub const RESERVED_USERNAMES: [&str; 19] = [
    "root",
    "bin",
    "daemon",
    "mail",
    "ftp",
    "http",
    "nobody",
    "dbus",
    "polkitd",
    "sddm",
    "git",
    "uuidd",
    "avahi",
    "colord",
    "rtkit",
    "systemd-network",
    "systemd-resolve",
    "systemd-timesync",
    "systemd-coredump",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    BadHostname,
    BadUsername,
    ReservedUsername,
    DiskNotFound(DiskId),
    DiskInUse(DiskId, InUse),
    DiskExcluded(DiskId, Excluded),
    HomeSameAsSystem,
    RootTooSmall,
    RootTooLarge,
    HomeTooSmall,
    HomeTooLarge,
    UnknownLocale,
    UnknownKeymap,
    UnknownTimezone,
    PasswordEmpty,
    PasswordMismatch,
    PassphraseTooShort,
    PassphraseMismatch,
}

impl Problem {
    /// The wizard step where this problem is fixed.
    pub fn step(&self) -> StepId {
        use Problem::*;
        match self {
            BadHostname | BadUsername | ReservedUsername | PasswordEmpty | PasswordMismatch => StepId::User,
            DiskNotFound(_) | DiskInUse(..) | DiskExcluded(..) | HomeSameAsSystem | HomeTooSmall | HomeTooLarge => {
                StepId::Disk
            }
            RootTooSmall | RootTooLarge | PassphraseTooShort | PassphraseMismatch => StepId::Storage,
            UnknownLocale | UnknownKeymap => StepId::Locale,
            UnknownTimezone => StepId::Timezone,
        }
    }
}

pub fn valid_hostname(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

pub fn valid_username(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0] == b'_')
        && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// What is wrong with a computer name, if anything.
pub fn hostname_problem(name: &str) -> Option<Problem> {
    (!valid_hostname(name)).then_some(Problem::BadHostname)
}

/// What is wrong with a user name, if anything (reserved names are reported before bad ones).
pub fn username_problem(name: &str) -> Option<Problem> {
    if RESERVED_USERNAMES.contains(&name) {
        Some(Problem::ReservedUsername)
    } else {
        (!valid_username(name)).then_some(Problem::BadUsername)
    }
}

pub const MIN_ROOT_GIB: u64 = 20;
pub const MIN_HOME_GIB: u64 = 10;

/// The largest `/` a disk of `disk_gib` takes: the 1 GiB ESP and alignment come off.
pub fn max_root_gib(disk_gib: u64) -> u64 {
    disk_gib.saturating_sub(2)
}

/// The largest `/home` a disk of `disk_gib` takes: alignment comes off.
pub fn max_home_gib(disk_gib: u64) -> u64 {
    disk_gib.saturating_sub(1)
}
const MIN_PASSPHRASE_LEN: usize = 8;

fn check_disk(id: &DiskId, inv: &Inventory, mode: &Mode, out: &mut Vec<Problem>) -> Option<u64> {
    let Some(disk) = inv.disks.iter().find(|d| &d.id == id) else {
        out.push(Problem::DiskNotFound(id.clone()));
        return None;
    };
    match &disk.availability {
        Availability::Available => {}
        // A busy disk is only a problem when we would really write to it.
        Availability::InUse(why) => {
            if *mode == Mode::Real {
                out.push(Problem::DiskInUse(id.clone(), why.clone()));
            }
        }
        Availability::Excluded(why) => out.push(Problem::DiskExcluded(id.clone(), why.clone())),
    }
    Some(disk_gib(disk))
}

pub fn disk_gib(d: &Disk) -> u64 {
    d.size_bytes >> 30
}

pub fn validate_plan(plan: &Plan, inv: &Inventory, mode: &Mode) -> Vec<Problem> {
    let mut out = Vec::new();
    out.extend(hostname_problem(&plan.hostname));
    out.extend(username_problem(&plan.username));
    let sys_gib = check_disk(&plan.system_disk, inv, mode, &mut out);
    let mut home_gib = None;
    if let Some(home) = &plan.home_disk {
        if *home == plan.system_disk {
            out.push(Problem::HomeSameAsSystem);
        } else {
            home_gib = check_disk(home, inv, mode, &mut out);
        }
    }
    if let Some(root) = plan.root_size_gib {
        if root < MIN_ROOT_GIB {
            out.push(Problem::RootTooSmall);
        } else if sys_gib.is_some_and(|g| root > max_root_gib(g)) {
            out.push(Problem::RootTooLarge);
        }
    }
    // Without a /home disk the size means nothing: /home lives on root.
    if let Some(home) = plan.home_size_gib.filter(|_| plan.home_disk.is_some()) {
        if home < MIN_HOME_GIB {
            out.push(Problem::HomeTooSmall);
        } else if home_gib.is_some_and(|g| home > max_home_gib(g)) {
            out.push(Problem::HomeTooLarge);
        }
    }
    if !inv.locales.contains(&plan.locale) {
        out.push(Problem::UnknownLocale);
    }
    if !inv.keymaps.contains(&plan.keymap) {
        out.push(Problem::UnknownKeymap);
    }
    if !inv.timezones.contains(&plan.timezone) {
        out.push(Problem::UnknownTimezone);
    }
    out
}

pub fn validate_secrets(plan: &Plan, s: &SecretsInput) -> Vec<Problem> {
    let mut out = password_problems(s);
    out.extend(passphrase_problems(plan.encrypt, s));
    out
}

/// The user password checks of [`validate_secrets`] alone.
pub fn password_problems(s: &SecretsInput) -> Vec<Problem> {
    if s.password.is_empty() {
        vec![Problem::PasswordEmpty]
    } else if s.password != s.password_again {
        vec![Problem::PasswordMismatch]
    } else {
        Vec::new()
    }
}

/// The passphrase checks of [`validate_secrets`] alone (none when the disk is not encrypted).
pub fn passphrase_problems(encrypt: bool, s: &SecretsInput) -> Vec<Problem> {
    let mut out = Vec::new();
    if encrypt {
        if s.passphrase.chars().count() < MIN_PASSPHRASE_LEN {
            out.push(Problem::PassphraseTooShort);
        } else if s.passphrase != s.passphrase_again {
            out.push(Problem::PassphraseMismatch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::SimReason;
    use crate::plan::{Bootloader, Distro, Filesystem};
    use crate::probe::system::CpuLevel;
    use std::path::PathBuf;

    const GIB: u64 = 1 << 30;

    fn disk(id: &str, gib: u64, availability: Availability) -> Disk {
        Disk {
            id: DiskId(id.into()),
            dev: PathBuf::from("/dev/x"),
            model: "M".into(),
            size_bytes: gib * GIB,
            transport: "nvme".into(),
            contents: vec![],
            availability,
        }
    }

    fn inv() -> Inventory {
        Inventory {
            disks: vec![
                disk("sys", 100, Availability::Available),
                disk("home", 200, Availability::Available),
                disk("usb", 32, Availability::InUse(InUse::InstallMedium)),
                disk("ro", 100, Availability::Excluded(Excluded::ReadOnly)),
            ],
            cpu_model: "cpu".into(),
            cpu_level: CpuLevel::V3,
            cpu_vendor: crate::probe::system::CpuVendor::Other,
            mem_bytes: 0,
            gpus: vec![],
            nvidia: crate::probe::gpu::NvidiaStatus::Absent,
            uefi: true,
            online: true,
            locales: vec!["es_ES.UTF-8".into()],
            keymaps: vec!["es".into()],
            timezones: vec!["Europe/Madrid".into()],
            zone_by_country: Default::default(),
        }
    }

    fn plan() -> Plan {
        Plan {
            version: 1,
            distro: Distro::Cachyos,
            locale: "es_ES.UTF-8".into(),
            keymap: "es".into(),
            timezone: "Europe/Madrid".into(),
            system_disk: DiskId("sys".into()),
            home_disk: None,
            root_size_gib: None,
            home_size_gib: None,
            filesystem: Filesystem::Btrfs,
            encrypt: false,
            bootloader: Bootloader::SystemdBoot,
            hostname: "flux-pc".into(),
            username: "adrao".into(),
        }
    }

    fn sim() -> Mode {
        Mode::Simulation(SimReason::DryRunFlag)
    }

    fn check(p: &Plan) -> Vec<Problem> {
        validate_plan(p, &inv(), &Mode::Real)
    }

    #[test]
    fn good_plan_has_no_problems() {
        assert_eq!(check(&plan()), vec![]);
    }

    #[test]
    fn hostnames() {
        assert!(valid_hostname("flux-pc"));
        assert!(!valid_hostname("Flux"));
        assert!(!valid_hostname("-a"));
        assert!(!valid_hostname("a-"));
        assert!(!valid_hostname(""));
        assert!(valid_hostname(&"a".repeat(63)));
        assert!(!valid_hostname(&"a".repeat(64)));
        let mut p = plan();
        p.hostname = "Flux".into();
        assert_eq!(check(&p), vec![Problem::BadHostname]);
    }

    #[test]
    fn usernames() {
        assert!(valid_username("adrao"));
        assert!(valid_username("_a-b9"));
        assert!(!valid_username("1abc"));
        assert!(!valid_username("Ab"));
        assert!(!valid_username(""));
        assert!(!valid_username(&"a".repeat(33)));
        assert!(valid_username(&"a".repeat(32)));
        let mut p = plan();
        p.username = "root".into();
        assert_eq!(check(&p), vec![Problem::ReservedUsername]);
        p.username = "1abc".into();
        assert_eq!(check(&p), vec![Problem::BadUsername]);
    }

    #[test]
    fn reserved_list_is_exact() {
        for n in ["root", "systemd-coredump", "http", "uuidd"] {
            assert!(RESERVED_USERNAMES.contains(&n));
        }
        assert_eq!(RESERVED_USERNAMES.len(), 19);
    }

    #[test]
    fn disk_in_use_only_matters_in_real_mode() {
        let mut p = plan();
        p.system_disk = DiskId("usb".into());
        assert_eq!(check(&p), vec![Problem::DiskInUse(DiskId("usb".into()), InUse::InstallMedium)]);
        assert_eq!(validate_plan(&p, &inv(), &sim()), vec![]);
    }

    #[test]
    fn disk_missing_or_excluded() {
        let mut p = plan();
        p.system_disk = DiskId("gone".into());
        assert_eq!(check(&p), vec![Problem::DiskNotFound(DiskId("gone".into()))]);
        p.system_disk = DiskId("ro".into());
        assert_eq!(check(&p), vec![Problem::DiskExcluded(DiskId("ro".into()), Excluded::ReadOnly)]);
        p.system_disk = DiskId("sys".into());
        p.home_disk = Some(DiskId("gone2".into()));
        assert_eq!(check(&p), vec![Problem::DiskNotFound(DiskId("gone2".into()))]);
    }

    #[test]
    fn home_disk_checks() {
        let mut p = plan();
        p.home_disk = Some(DiskId("home".into()));
        assert_eq!(check(&p), vec![]);
        p.home_disk = Some(DiskId("sys".into()));
        assert_eq!(check(&p), vec![Problem::HomeSameAsSystem]);
    }

    #[test]
    fn home_disk_in_use_or_excluded_or_missing() {
        let mut p = plan();
        p.home_disk = Some(DiskId("usb".into()));
        assert_eq!(check(&p), vec![Problem::DiskInUse(DiskId("usb".into()), InUse::InstallMedium)]);
        assert_eq!(validate_plan(&p, &inv(), &sim()), vec![]);
        p.home_disk = Some(DiskId("ro".into()));
        assert_eq!(check(&p), vec![Problem::DiskExcluded(DiskId("ro".into()), Excluded::ReadOnly)]);
        assert_eq!(
            validate_plan(&p, &inv(), &sim()),
            vec![Problem::DiskExcluded(DiskId("ro".into()), Excluded::ReadOnly)]
        );
        p.home_disk = Some(DiskId("gone".into()));
        assert_eq!(check(&p), vec![Problem::DiskNotFound(DiskId("gone".into()))]);
    }

    #[test]
    fn non_ascii_names_are_rejected() {
        assert!(!valid_hostname("fluxé"));
        assert!(!valid_username("adrão"));
        let mut p = plan();
        p.hostname = "fluxé".into();
        p.username = "adrão".into();
        assert_eq!(check(&p), vec![Problem::BadHostname, Problem::BadUsername]);
    }

    #[test]
    fn root_size_bounds() {
        let mut p = plan();
        p.root_size_gib = Some(19);
        assert_eq!(check(&p), vec![Problem::RootTooSmall]);
        p.root_size_gib = Some(20);
        assert_eq!(check(&p), vec![]);
        p.root_size_gib = Some(98);
        assert_eq!(check(&p), vec![]);
        p.root_size_gib = Some(99);
        assert_eq!(check(&p), vec![Problem::RootTooLarge]);
    }

    #[test]
    fn home_size_bounds() {
        let mut p = plan();
        p.home_size_gib = Some(5);
        assert_eq!(check(&p), vec![], "no /home disk: the size is ignored");
        p.home_disk = Some(DiskId("home".into()));
        assert_eq!(check(&p), vec![Problem::HomeTooSmall]);
        p.home_size_gib = Some(10);
        assert_eq!(check(&p), vec![]);
        p.home_size_gib = Some(199);
        assert_eq!(check(&p), vec![]);
        p.home_size_gib = Some(200);
        assert_eq!(check(&p), vec![Problem::HomeTooLarge]);
    }

    #[test]
    fn unknown_catalog_entries() {
        let mut p = plan();
        p.locale = "xx".into();
        p.keymap = "xx".into();
        p.timezone = "xx".into();
        assert_eq!(check(&p), vec![Problem::UnknownLocale, Problem::UnknownKeymap, Problem::UnknownTimezone]);
    }

    fn secrets(pw: &str, pw2: &str, pp: &str, pp2: &str) -> SecretsInput {
        SecretsInput {
            password: pw.into(),
            password_again: pw2.into(),
            passphrase: pp.into(),
            passphrase_again: pp2.into(),
        }
    }

    #[test]
    fn password_rules() {
        let p = plan();
        assert_eq!(validate_secrets(&p, &secrets("a", "a", "", "")), vec![]);
        assert_eq!(validate_secrets(&p, &secrets("", "", "", "")), vec![Problem::PasswordEmpty]);
        assert_eq!(validate_secrets(&p, &secrets("a", "b", "", "")), vec![Problem::PasswordMismatch]);
    }

    #[test]
    fn passphrase_rules() {
        let mut p = plan();
        p.encrypt = true;
        assert_eq!(validate_secrets(&p, &secrets("a", "a", "12345678", "12345678")), vec![]);
        assert_eq!(validate_secrets(&p, &secrets("a", "a", "1234567", "1234567")), vec![Problem::PassphraseTooShort]);
        assert_eq!(validate_secrets(&p, &secrets("a", "a", "12345678", "12345679")), vec![Problem::PassphraseMismatch]);
        p.encrypt = false;
        assert_eq!(validate_secrets(&p, &secrets("a", "a", "x", "y")), vec![]);
    }

    #[test]
    fn problems_map_to_steps() {
        let d = || DiskId("d".into());
        assert_eq!(Problem::BadHostname.step(), StepId::User);
        assert_eq!(Problem::BadUsername.step(), StepId::User);
        assert_eq!(Problem::ReservedUsername.step(), StepId::User);
        assert_eq!(Problem::PasswordEmpty.step(), StepId::User);
        assert_eq!(Problem::PasswordMismatch.step(), StepId::User);
        assert_eq!(Problem::DiskInUse(d(), InUse::Swap).step(), StepId::Disk);
        assert_eq!(Problem::DiskNotFound(d()).step(), StepId::Disk);
        assert_eq!(Problem::DiskExcluded(d(), Excluded::TooSmall).step(), StepId::Disk);
        assert_eq!(Problem::HomeSameAsSystem.step(), StepId::Disk);
        assert_eq!(Problem::HomeTooSmall.step(), StepId::Disk);
        assert_eq!(Problem::HomeTooLarge.step(), StepId::Disk);
        assert_eq!(Problem::RootTooSmall.step(), StepId::Storage);
        assert_eq!(Problem::RootTooLarge.step(), StepId::Storage);
        assert_eq!(Problem::PassphraseTooShort.step(), StepId::Storage);
        assert_eq!(Problem::PassphraseMismatch.step(), StepId::Storage);
        assert_eq!(Problem::UnknownLocale.step(), StepId::Locale);
        assert_eq!(Problem::UnknownKeymap.step(), StepId::Locale);
        assert_eq!(Problem::UnknownTimezone.step(), StepId::Timezone);
    }
}
