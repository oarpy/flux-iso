//! Read-only probing of the machine: files under a root prefix plus commands behind [`Runner`].

use std::collections::BTreeMap;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub mod catalogs;
pub mod disks;
pub mod gpu;
pub mod system;

use catalogs::AppCatalog;
use disks::Disk;
use gpu::NvidiaStatus;
use system::{CpuLevel, CpuVendor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub disks: Vec<Disk>,
    pub cpu_model: String,
    pub cpu_level: CpuLevel,
    pub cpu_vendor: CpuVendor,
    pub mem_bytes: u64,
    pub gpus: Vec<String>,
    pub nvidia: NvidiaStatus,
    pub uefi: bool,
    pub online: bool,
    pub locales: Vec<String>,
    pub keymaps: Vec<String>,
    pub timezones: Vec<String>,
    /// Country code → first zone of that country in `zone1970.tab`.
    pub zone_by_country: BTreeMap<String, String>,
    pub apps: AppCatalog,
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
}

/// Everything the wizard shows about the machine. Disks and the app catalog are required; hardware facts degrade.
pub fn collect(root: &Path, flux_dir: &Path, runner: &dyn Runner) -> Result<Inventory, String> {
    let disks = disks::collect(runner, root)?;
    let catalog_path = flux_dir.join("install/optional-packages.json");
    let catalog = std::fs::read_to_string(&catalog_path).map_err(|e| format!("{}: {e}", catalog_path.display()))?;
    let apps = catalogs::apps(&catalog)?;

    let cpuinfo = read(root, "proc/cpuinfo");
    let ldso = root.join("lib/ld-linux-x86-64.so.2");
    let ldso_help = runner.output(&ldso.to_string_lossy(), &["--help"]).unwrap_or_default();
    let zone_tab = read(root, "usr/share/zoneinfo/zone1970.tab");
    let lspci = runner.output("lspci", &["-mm"]).unwrap_or_default();
    let nvidia = gpu::nvidia_status(runner.output("lspci", &["-nn"]));

    Ok(Inventory {
        disks,
        cpu_model: system::cpu_model(&cpuinfo).unwrap_or_default(),
        cpu_level: system::cpu_level(&ldso_help, &cpuinfo),
        cpu_vendor: system::cpu_vendor(&cpuinfo),
        mem_bytes: system::mem_total_bytes(&read(root, "proc/meminfo")).unwrap_or(0),
        gpus: system::gpu_names(&lspci),
        nvidia,
        uefi: root.join("sys/firmware/efi").exists(),
        online: runner.online(),
        locales: catalogs::utf8_locales(&read(root, "usr/share/i18n/SUPPORTED")),
        keymaps: catalogs::keymaps(&root.join("usr/share/kbd/keymaps")),
        timezones: catalogs::timezones(&zone_tab),
        zone_by_country: catalogs::zone_by_country(&zone_tab),
        apps,
    })
}

pub trait Runner {
    /// Runs `program` and returns its stdout; a non-zero exit is an error.
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String>;
    /// Whether the machine can reach the internet.
    fn online(&self) -> bool;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let out = Command::new(program).args(args).output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(io::Error::other(format!("{program} failed: {}", err.trim())));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn online(&self) -> bool {
        let Ok(mut addrs) = "archlinux.org:443".to_socket_addrs() else { return false };
        addrs.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
    }
}
