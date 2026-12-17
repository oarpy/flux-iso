#![allow(dead_code)]

use flux_iso::probe::Runner;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

/// Canned command output keyed by `"program arg1 arg2…"`.
pub struct FakeRunner {
    pub outputs: HashMap<String, String>,
    pub online: bool,
}

impl Runner for FakeRunner {
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let key = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
        self.outputs
            .get(&key)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no fake output for `{key}`")))
    }

    fn online(&self) -> bool {
        self.online
    }
}

/// Records every call as `"program arg1 arg2…"`; answers from canned outputs and failures.
#[derive(Default)]
pub struct RecordingRunner {
    pub outputs: HashMap<String, Vec<String>>,
    pub failures: HashMap<String, String>,
    pub online: Rc<Cell<bool>>,
    /// When a successful call's key starts with this, `online` becomes true.
    pub online_after: Option<String>,
    pub calls: Rc<RefCell<Vec<String>>>,
}

impl Runner for RecordingRunner {
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let key = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
        self.calls.borrow_mut().push(key.clone());
        if let Some(stderr) = self.failures.get(&key) {
            return Err(io::Error::other(stderr.clone()));
        }
        if let Some(prefix) = &self.online_after
            && key.starts_with(prefix.as_str())
        {
            self.online.set(true);
        }
        // Outputs are served in order and the last repeats: the n-th call of a key gets the n-th output.
        let seen = self.calls.borrow().iter().filter(|c| **c == key).count();
        match self.outputs.get(&key) {
            Some(list) if !list.is_empty() => Ok(list[(seen - 1).min(list.len() - 1)].clone()),
            _ => Ok(String::new()),
        }
    }

    fn online(&self) -> bool {
        self.online.get()
    }
}

pub mod keys;
pub mod render;

/// The fake machine of `tests/fixtures`, with `lsblk` output of the caller's choosing.
pub fn fixture_runner(lsblk_json: &str) -> FakeRunner {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let root = dir.join("root");
    let lsblk = format!("lsblk {}", flux_iso::probe::disks::LSBLK_ARGS.join(" "));
    let outputs = HashMap::from([
        (lsblk, lsblk_json.to_string()),
        (
            format!("{}/lib/ld-linux-x86-64.so.2 --help", root.display()),
            include_str!("../fixtures/ldso-v3.txt").to_string(),
        ),
        ("lspci -mm".to_string(), include_str!("../fixtures/lspci-mm.txt").to_string()),
        ("lspci -nn".to_string(), include_str!("../fixtures/lspci-nn-hybrid.txt").to_string()),
    ]);
    FakeRunner { outputs, online: true }
}

pub const LSBLK_TWO_DISKS: &str = include_str!("../fixtures/lsblk-two-disks-usb.json");

/// The inventory of `tests/fixtures` (three disks, UEFI, online, x86-64-v3, es_AR / la-latin1).
pub fn fixture_inventory() -> flux_iso::probe::Inventory {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    flux_iso::probe::collect(&dir.join("root"), &dir.join("flux"), &fixture_runner(LSBLK_TWO_DISKS)).unwrap()
}

/// CachyOS, `es_AR.UTF-8` / `la-latin1`, Buenos Aires, the NVMe as system disk and the SATA disk for `/home`,
/// btrfs on LUKS, systemd-boot, `flux-pc` / `adrao`, Hyprland and one app of the catalog.
pub fn fixture_plan() -> flux_iso::plan::Plan {
    use flux_iso::plan::{Bootloader, Compositor, Distro, Filesystem, Plan};
    let inv = fixture_inventory();
    let disk = |model: &str| inv.disks.iter().find(|d| d.model == model).unwrap().id.clone();
    Plan {
        version: 1,
        distro: Distro::Cachyos,
        locale: "es_AR.UTF-8".into(),
        keymap: "la-latin1".into(),
        timezone: "America/Argentina/Buenos_Aires".into(),
        system_disk: disk("Samsung SSD 980 PRO 2TB"),
        home_disk: Some(disk("WDC WD40EFRX-68N32N0")),
        root_size_gib: None,
        filesystem: Filesystem::Btrfs,
        encrypt: true,
        bootloader: Bootloader::SystemdBoot,
        hostname: "flux-pc".into(),
        username: "adrao".into(),
        compositor: Compositor::Hyprland,
        optional_pkgs: vec!["glab".into()],
    }
}
