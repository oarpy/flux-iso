//! Distro data: kernels, package lists, repositories.

pub mod cachyos;
pub mod pacman_conf;

use crate::plan::{Compositor, Distro};

/// What `flux-firstboot` needs on the new system. Cage needs polkit (or the
/// seatd service) to open its session as the new user.
pub const FIRSTBOOT_PACKAGES: [&str; 5] = ["cage", "foot", "git", "ttf-iosevka-nerd", "polkit"];

pub fn kernel(d: Distro) -> &'static str {
    match d {
        Distro::Arch => "linux",
        Distro::Cachyos => "linux-cachyos",
    }
}

pub fn base_packages(d: Distro) -> &'static [&'static str] {
    match d {
        Distro::Arch => &["base", "linux", "linux-firmware", "sudo", "networkmanager", "nano", "man-db"],
        Distro::Cachyos => &[
            "base",
            "linux-cachyos",
            "linux-firmware",
            "sudo",
            "networkmanager",
            "nano",
            "man-db",
            "cachyos-keyring",
            "cachyos-mirrorlist",
            "cachyos-v3-mirrorlist",
            "cachyos-v4-mirrorlist",
            "cachyos-settings",
        ],
    }
}

/// True when `pacstrap` must copy the live keyring (it holds the CachyOS key); false means `pacstrap -K`.
pub fn host_keyring(d: Distro) -> bool {
    d == Distro::Cachyos
}

/// Compositors Flux installs at first boot have no package here.
pub fn compositor_package(c: Compositor) -> Option<&'static str> {
    match c {
        Compositor::Hyprland => Some("hyprland"),
        Compositor::Niri => Some("niri"),
        Compositor::Sway => Some("sway"),
        Compositor::Mango | Compositor::Umbriel => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernels_and_keyring() {
        assert_eq!(kernel(Distro::Arch), "linux");
        assert_eq!(kernel(Distro::Cachyos), "linux-cachyos");
        assert!(host_keyring(Distro::Cachyos) && !host_keyring(Distro::Arch));
        assert_eq!(compositor_package(Compositor::Mango), None);
        assert_eq!(compositor_package(Compositor::Sway), Some("sway"));
    }
}
