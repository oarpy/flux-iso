//! Step 13: Flux's first boot (payload, script, unit, env file) and the live system's Wi-Fi network.

use crate::engine::exec::FileBody;
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::{TARGET, wifi};
use crate::plan::validate::username_problem;

pub const CLONE_DEST: &str = ".cache/flux-installer";
pub const FIRSTBOOT_SCRIPT: &str = "flux-firstboot";
pub const FIRSTBOOT_UNIT: &str = "flux-firstboot.service";
pub const FIRSTBOOT_ENV: &str = "/etc/flux-iso/firstboot.env";

/// The env file of the first-boot script: plain `KEY=value` lines, parsed literally (never sourced).
/// Only the user: Flux's own installer asks for the compositor and the apps on first boot.
pub fn firstboot_env(user: &str) -> Result<String, StepError> {
    if username_problem(user).is_some() {
        return Err(StepError(format!("invalid user name for the first-boot file: {user:?}")));
    }
    Ok(format!("FLUX_USER={user}\n"))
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
    let env = firstboot_env(&user)?;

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
        assert_eq!(firstboot_env("adrao").unwrap(), "FLUX_USER=adrao\n");
        for bad in ["", "Bad", "a\nFLUX_X=1", "root", "a b"] {
            assert!(firstboot_env(bad).is_err(), "{bad:?}");
        }
    }
}
