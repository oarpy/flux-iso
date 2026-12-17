//! CachyOS repositories (port of `modules/omi/distros/cachyos/distro.sh`).

use crate::distro::pacman_conf::{with_architecture, with_repos};
use crate::probe::system::CpuLevel;

pub const KEY: &str = "F3B607488DB35A47";
pub const KEYSERVER: &str = "keyserver.ubuntu.com";
pub const BOOTSTRAP_SERVER: &str = "https://mirror.cachyos.org/repo/$arch/$repo";
pub const BOOTSTRAP_PACKAGES: [&str; 4] =
    ["cachyos-keyring", "cachyos-mirrorlist", "cachyos-v3-mirrorlist", "cachyos-v4-mirrorlist"];

pub fn repo_block(level: CpuLevel) -> String {
    let v = match level {
        CpuLevel::V3 => Some("v3"),
        CpuLevel::V4 => Some("v4"),
        CpuLevel::X86_64 => None,
    };
    let mut out = String::new();
    if let Some(v) = v {
        for repo in [format!("cachyos-{v}"), format!("cachyos-core-{v}"), format!("cachyos-extra-{v}")] {
            out.push_str(&format!("[{repo}]\nInclude = /etc/pacman.d/cachyos-{v}-mirrorlist\n\n"));
        }
    }
    out.push_str("[cachyos]\nInclude = /etc/pacman.d/cachyos-mirrorlist\n");
    out
}

pub fn architectures(level: CpuLevel) -> &'static str {
    match level {
        CpuLevel::V4 => "x86_64 x86_64_v3 x86_64_v4",
        CpuLevel::V3 => "x86_64 x86_64_v3",
        CpuLevel::X86_64 => "auto",
    }
}

pub fn config_for(conf: &str, level: CpuLevel) -> Result<String, String> {
    with_architecture(&with_repos(conf, &repo_block(level))?, architectures(level))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks() {
        assert_eq!(
            repo_block(CpuLevel::V3),
            "[cachyos-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos-core-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos-extra-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n\n[cachyos]\nInclude = /etc/pacman.d/cachyos-mirrorlist\n"
        );
        let v4 = repo_block(CpuLevel::V4);
        assert!(v4.contains("[cachyos-core-v4]") && v4.contains("cachyos-v4-mirrorlist") && !v4.contains("v3"));
        assert_eq!(repo_block(CpuLevel::X86_64), "[cachyos]\nInclude = /etc/pacman.d/cachyos-mirrorlist\n");
    }

    #[test]
    fn architectures_and_config() {
        assert_eq!(architectures(CpuLevel::V4), "x86_64 x86_64_v3 x86_64_v4");
        assert_eq!(architectures(CpuLevel::V3), "x86_64 x86_64_v3");
        assert_eq!(architectures(CpuLevel::X86_64), "auto");
        let conf = include_str!("../../tests/fixtures/root/etc/pacman.conf");
        let out = config_for(conf, CpuLevel::V3).unwrap();
        assert!(out.contains("[cachyos-v3]") && out.contains("Architecture = x86_64 x86_64_v3"));
        assert!(config_for("[options]\n", CpuLevel::V3).is_err());
    }
}
