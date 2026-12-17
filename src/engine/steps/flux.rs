//! Step 13: Flux's first boot (payload, script, unit, env file) and the live system's Wi-Fi network.

use crate::engine::exec::FileBody;
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::{TARGET, wifi};
use crate::plan::Compositor;
use crate::plan::validate::username_problem;

pub const CLONE_DEST: &str = ".cache/flux-installer";
pub const FIRSTBOOT_SCRIPT: &str = "flux-firstboot";
pub const FIRSTBOOT_UNIT: &str = "flux-firstboot.service";
pub const FIRSTBOOT_ENV: &str = "/etc/flux-iso/firstboot.env";

/// The env file of the first-boot script: plain `KEY=value` lines, parsed literally (never sourced).
pub fn firstboot_env(user: &str, compositor: Compositor, pkgs: &[String]) -> Result<String, StepError> {
    if username_problem(user).is_some() {
        return Err(StepError(format!("invalid user name for the first-boot file: {user:?}")));
    }
    for p in pkgs {
        let ok = !p.is_empty() && p.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '@' | '.' | '_' | '+' | '-'));
        if !ok {
            return Err(StepError(format!("invalid package name for the first-boot file: {p:?}")));
        }
    }
    Ok(format!("FLUX_USER={user}\nFLUX_COMPOSITORS={}\nFLUX_OPTIONAL_PKGS=\"{}\"\n", compositor.id(), pkgs.join(" ")))
}

pub fn flux(job: &mut Job) -> StepResult {
    let user = job.ctx.plan.username.clone();
    let flux_dir = job.ctx.flux_dir.to_string_lossy().into_owned();
    let fb_dir = job.ctx.firstboot_dir.to_string_lossy().into_owned();
    let script = format!("{}/{FIRSTBOOT_SCRIPT}", fb_dir.trim_end_matches('/'));
    let unit = format!("{}/{FIRSTBOOT_UNIT}", fb_dir.trim_end_matches('/'));

    for path in [&flux_dir, &script, &unit] {
        if !job.exists(path) {
            if !job.sim() {
                return Err(StepError(format!("{path} does not exist on the live system")));
            }
            job.note(&format!("warning: {path} does not exist (simulation: continuing)"));
        }
    }
    let env = firstboot_env(&user, job.ctx.plan.compositor, &job.ctx.plan.optional_pkgs)?;

    let home_cache = format!("/home/{user}/.cache");
    let owner = format!("{user}:{user}");
    let clone = format!("/home/{user}/{CLONE_DEST}");
    job.chroot(&["install", "-d", "-o", &user, "-g", &user, "-m", "0755", &home_cache])?;
    job.run("cp", &["-a", &flux_dir, &format!("{TARGET}{clone}")])?;
    job.chroot(&["chown", "-R", &owner, &clone])?;
    job.run("install", &["-D", "-m", "0755", &script, &format!("{TARGET}/usr/local/bin/{FIRSTBOOT_SCRIPT}")])?;
    job.run("install", &["-D", "-m", "0644", &unit, &format!("{TARGET}/etc/systemd/system/{FIRSTBOOT_UNIT}")])?;
    job.write(FIRSTBOOT_ENV, 0o644, FileBody::text(env))?;
    job.chroot(&["systemctl", "enable", FIRSTBOOT_UNIT])?;
    copy_wifi(job)
}

/// Copies the live system's Wi-Fi network (key from iwd's profile) to a 0600 NetworkManager profile.
fn copy_wifi(job: &mut Job) -> StepResult {
    let iw = match job.output("iw", &["dev"]) {
        Ok(o) => o,
        Err(e) => {
            job.note(&format!("no Wi-Fi network to copy ({})", e.0));
            return Ok(());
        }
    };
    let Some(ssid) = wifi::connected_ssid(&iw) else {
        job.note("no Wi-Fi network to copy");
        return Ok(());
    };
    if ssid.chars().any(char::is_control) {
        job.note("no Wi-Fi network to copy: the network name has control characters");
        return Ok(());
    }
    let profile = job.read(&format!("/var/lib/iwd/{}.psk", wifi::iwd_file_name(&ssid)));
    let Some(psk) = profile.as_deref().and_then(wifi::iwd_passphrase) else {
        job.note(&format!("no saved Wi-Fi key for {ssid}"));
        return Ok(());
    };
    let path = format!("/etc/NetworkManager/system-connections/{}.nmconnection", wifi::nm_file_name(&ssid));
    job.write(&path, 0o600, wifi::nm_profile(&ssid, psk))?;
    job.note(&format!("copied the Wi-Fi network {ssid} to the new system"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_lines() {
        let pkgs = ["zen-browser-bin".to_string(), "glab".to_string()];
        assert_eq!(
            firstboot_env("adrao", Compositor::Hyprland, &pkgs).unwrap(),
            "FLUX_USER=adrao\nFLUX_COMPOSITORS=hyprland\nFLUX_OPTIONAL_PKGS=\"zen-browser-bin glab\"\n"
        );
        assert!(firstboot_env("a", Compositor::Hyprland, &[]).unwrap().ends_with("FLUX_OPTIONAL_PKGS=\"\"\n"));
        assert!(firstboot_env("a", Compositor::Hyprland, &["a\"b".into()]).is_err());
        assert!(firstboot_env("a", Compositor::Hyprland, &["$(x)".into()]).is_err());
        for bad in ["", "Bad", "a\nFLUX_X=1", "root", "a b"] {
            assert!(firstboot_env(bad, Compositor::Hyprland, &[]).is_err(), "{bad:?}");
        }
    }
}
