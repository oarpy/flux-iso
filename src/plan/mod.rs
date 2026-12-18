//! The installation plan (JSON, no secrets), the wizard's draft and the secrets input.

pub mod validate;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Write};
use std::path::Path;

macro_rules! choice_enum {
    ($name:ident { $($var:ident => $label:expr, $id:expr);+ $(;)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($var),+ }

        impl $name {
            pub const ALL: [Self; [$(Self::$var),+].len()] = [$(Self::$var),+];

            pub fn label(&self) -> &'static str {
                match self { $(Self::$var => $label),+ }
            }

            /// The serde string of the variant: what files, entries and logs carry.
            pub fn id(&self) -> &'static str {
                match self { $(Self::$var => $id),+ }
            }
        }
    };
}

choice_enum!(Distro { Arch => "Arch Linux", "arch"; Cachyos => "CachyOS", "cachyos" });
choice_enum!(Filesystem { Btrfs => "Btrfs", "btrfs"; Ext4 => "ext4", "ext4" });
choice_enum!(Bootloader { SystemdBoot => "systemd-boot", "systemd-boot"; Grub => "GRUB", "grub" });

/// Stable link path of a disk (e.g. `/dev/disk/by-id/...`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DiskId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: u32,
    pub distro: Distro,
    pub locale: String,
    pub keymap: String,
    pub timezone: String,
    pub system_disk: DiskId,
    pub home_disk: Option<DiskId>,
    /// Size of the root partition (inside LUKS when `encrypt`) in GiB. `Some(n)`: root is `n` GiB and the rest
    /// of the system disk is left unallocated (free space). `None`: root takes the whole system disk after the
    /// 1 GiB ESP. `/home` lives on root (btrfs `@home` subvolume, or a directory) unless `home_disk` is set, in
    /// which case `/home` goes there (see `home_size_gib`).
    pub root_size_gib: Option<u64>,
    /// Size of the `/home` partition (inside LUKS when `encrypt`) in GiB, when `home_disk` is set. `Some(n)`:
    /// `/home` is `n` GiB and the rest of the home disk is left unallocated. `None`: `/home` takes the whole disk.
    /// Ignored without a `home_disk`.
    #[serde(default)]
    pub home_size_gib: Option<u64>,
    pub filesystem: Filesystem,
    pub encrypt: bool,
    pub bootloader: Bootloader,
    pub hostname: String,
    pub username: String,
}

#[derive(Debug)]
pub enum PlanError {
    Io(io::Error),
    Json(String),
    Version(u32),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::Io(e) => write!(f, "i/o error: {e}"),
            PlanError::Json(e) => write!(f, "invalid plan: {e}"),
            PlanError::Version(v) => write!(f, "unsupported plan version {v} (expected 1)"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<io::Error> for PlanError {
    fn from(e: io::Error) -> Self {
        PlanError::Io(e)
    }
}

impl Plan {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plan serializes")
    }

    pub fn from_json(s: &str) -> Result<Plan, PlanError> {
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let v: VersionOnly = serde_json::from_str(s).map_err(|e| PlanError::Json(e.to_string()))?;
        if v.version != 1 {
            return Err(PlanError::Version(v.version));
        }
        serde_json::from_str(s).map_err(|e| PlanError::Json(e.to_string()))
    }

    /// Writes the plan with mode 0600 (set at creation, never world-readable).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        // An existing file keeps its old mode; force 0600 either way.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(self.to_json().as_bytes())?;
        f.write_all(b"\n")
    }

    pub fn load(path: &Path) -> Result<Plan, PlanError> {
        Plan::from_json(&std::fs::read_to_string(path)?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepId {
    Distro,
    Locale,
    Timezone,
    Disk,
    Storage,
    User,
    Summary,
}

impl StepId {
    pub const ALL: [StepId; 7] = [
        StepId::Distro,
        StepId::Locale,
        StepId::Timezone,
        StepId::Disk,
        StepId::Storage,
        StepId::User,
        StepId::Summary,
    ];
    /// How many steps the wizard has.
    pub const COUNT: usize = Self::ALL.len();

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub distro: Option<Distro>,
    pub locale: Option<String>,
    pub keymap: Option<String>,
    pub timezone: Option<String>,
    pub system_disk: Option<DiskId>,
    pub home_disk: Option<DiskId>,
    pub root_size_gib: Option<u64>,
    #[serde(default)]
    pub home_size_gib: Option<u64>,
    pub filesystem: Filesystem,
    pub encrypt: bool,
    pub bootloader: Bootloader,
    pub hostname: Option<String>,
    pub username: Option<String>,
}

impl Default for Draft {
    fn default() -> Self {
        Draft {
            distro: None,
            locale: None,
            keymap: None,
            timezone: None,
            system_disk: None,
            home_disk: None,
            root_size_gib: None,
            home_size_gib: None,
            filesystem: Filesystem::Btrfs,
            encrypt: false,
            bootloader: Bootloader::SystemdBoot,
            hostname: None,
            username: None,
        }
    }
}

impl Draft {
    /// Steps whose required field is still unset, in wizard order.
    pub fn missing(&self) -> Vec<StepId> {
        let mut out = Vec::new();
        if self.distro.is_none() {
            out.push(StepId::Distro);
        }
        if self.locale.is_none() || self.keymap.is_none() {
            out.push(StepId::Locale);
        }
        if self.timezone.is_none() {
            out.push(StepId::Timezone);
        }
        if self.system_disk.is_none() {
            out.push(StepId::Disk);
        }
        if self.hostname.is_none() || self.username.is_none() {
            out.push(StepId::User);
        }
        out
    }

    pub fn to_plan(&self) -> Option<Plan> {
        Some(Plan {
            version: 1,
            distro: self.distro?,
            locale: self.locale.clone()?,
            keymap: self.keymap.clone()?,
            timezone: self.timezone.clone()?,
            system_disk: self.system_disk.clone()?,
            home_disk: self.home_disk.clone(),
            root_size_gib: self.root_size_gib,
            // Only a /home disk has a /home size.
            home_size_gib: self.home_size_gib.filter(|_| self.home_disk.is_some()),
            filesystem: self.filesystem,
            encrypt: self.encrypt,
            bootloader: self.bootloader,
            hostname: self.hostname.clone()?,
            username: self.username.clone()?,
        })
    }
}

impl From<Plan> for Draft {
    fn from(p: Plan) -> Self {
        Draft {
            distro: Some(p.distro),
            locale: Some(p.locale),
            keymap: Some(p.keymap),
            timezone: Some(p.timezone),
            system_disk: Some(p.system_disk),
            home_disk: p.home_disk,
            root_size_gib: p.root_size_gib,
            home_size_gib: p.home_size_gib,
            filesystem: p.filesystem,
            encrypt: p.encrypt,
            bootloader: p.bootloader,
            hostname: Some(p.hostname),
            username: Some(p.username),
        }
    }
}

/// Passwords typed in the wizard. Never serialized; `Debug` hides every field.
#[derive(Default, Clone)]
pub struct SecretsInput {
    pub password: String,
    pub password_again: String,
    pub passphrase: String,
    pub passphrase_again: String,
}

impl fmt::Debug for SecretsInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretsInput")
            .field("password", &"<hidden>")
            .field("password_again", &"<hidden>")
            .field("passphrase", &"<hidden>")
            .field("passphrase_again", &"<hidden>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_the_serde_string() {
        fn check<T: Serialize + Copy>(all: &[T], id: impl Fn(&T) -> &'static str) {
            for v in all {
                assert_eq!(serde_json::to_value(v).unwrap(), serde_json::Value::String(id(v).into()));
            }
        }
        check(&Distro::ALL, Distro::id);
        check(&Filesystem::ALL, Filesystem::id);
        check(&Bootloader::ALL, Bootloader::id);
    }

    fn full_plan() -> Plan {
        Plan {
            version: 1,
            distro: Distro::Cachyos,
            locale: "es_ES.UTF-8".into(),
            keymap: "es".into(),
            timezone: "Europe/Madrid".into(),
            system_disk: DiskId("/dev/disk/by-id/nvme-X".into()),
            home_disk: None,
            root_size_gib: None,
            home_size_gib: None,
            filesystem: Filesystem::Btrfs,
            encrypt: false,
            bootloader: Bootloader::SystemdBoot,
            hostname: "flux".into(),
            username: "rao".into(),
        }
    }

    #[test]
    fn round_trip() {
        let p = full_plan();
        assert_eq!(Plan::from_json(&p.to_json()).unwrap(), p);
    }

    #[test]
    fn json_fields() {
        let j = full_plan().to_json();
        assert!(j.contains("\"distro\": \"cachyos\""));
        assert!(j.contains("\"bootloader\": \"systemd-boot\""));
        assert!(j.contains("\"version\": 1"));
    }

    #[test]
    fn home_size_is_optional_in_json() {
        let j = full_plan().to_json().replace("  \"home_size_gib\": null,\n", "");
        assert!(!j.contains("home_size_gib"));
        assert_eq!(Plan::from_json(&j).unwrap(), full_plan());
    }

    #[test]
    fn draft_drops_the_home_size_without_a_home_disk() {
        let mut d = Draft::from(full_plan());
        d.home_size_gib = Some(100);
        assert_eq!(d.to_plan().unwrap().home_size_gib, None);
        d.home_disk = Some(DiskId("/dev/disk/by-id/ata-Y".into()));
        assert_eq!(d.to_plan().unwrap().home_size_gib, Some(100));
    }

    #[test]
    fn rejects_unknown_field() {
        let j = full_plan().to_json().replacen('{', "{\"password\": \"x\",", 1);
        assert!(matches!(Plan::from_json(&j), Err(PlanError::Json(_))));
    }

    #[test]
    fn rejects_other_version() {
        let j = full_plan().to_json().replace("\"version\": 1", "\"version\": 2");
        assert!(matches!(Plan::from_json(&j), Err(PlanError::Version(2))));
    }

    #[test]
    fn version_checked_before_schema() {
        let j =
            full_plan().to_json().replace("\"version\": 1", "\"version\": 2").replacen('{', "{\"new_field\": 1,", 1);
        assert!(matches!(Plan::from_json(&j), Err(PlanError::Version(2))));
    }

    #[test]
    fn save_is_0600_and_loads() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plan.json");
        full_plan().save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Plan::load(&path).unwrap(), full_plan());
    }

    #[test]
    fn secrets_debug_hidden() {
        let s = SecretsInput { password: "hunter2".into(), ..Default::default() };
        assert!(!format!("{s:?}").contains("hunter2"));
    }

    #[test]
    fn draft_missing_and_to_plan() {
        use StepId::*;
        let mut d = Draft::default();
        assert_eq!(d.missing(), vec![Distro, Locale, Timezone, Disk, User]);
        assert!(d.to_plan().is_none());
        let p = full_plan();
        d = Draft::from(p.clone());
        assert!(d.missing().is_empty());
        assert_eq!(d.to_plan(), Some(p));
    }

    #[test]
    fn labels_and_steps() {
        assert_eq!(Distro::Cachyos.label(), "CachyOS");
        assert_eq!(Bootloader::SystemdBoot.label(), "systemd-boot");
        assert_eq!(StepId::COUNT, 7);
        assert_eq!(StepId::Summary.index(), 6);
        assert_eq!(StepId::ALL[3], StepId::Disk);
    }
}
