//! Steps 9 and 10: system configuration and the user.

use crate::engine::exec::{Cmd, FileBody, Secret};
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::layout::{mkinitcpio_dropin, part};
use crate::engine::{CRYPTTAB_HOME, HOME_KEYFILE, TARGET};
use crate::plan::Distro;
use crate::probe::gpu::NvidiaSetup;

const SUDOERS: &str = "/etc/sudoers.d/10-wheel";
const SUDOERS_STAGING: &str = "/etc/sudoers.d/10-wheel.tmp";
const SUDOERS_LINE: &str = "%wheel ALL=(ALL:ALL) ALL\n";

pub fn system(job: &mut Job) -> StepResult {
    let ctx = job.ctx;
    let plan = &ctx.plan;

    job.chroot(&["ln", "-sf", &format!("/usr/share/zoneinfo/{}", plan.timezone), "/etc/localtime"])?;
    job.chroot(&["hwclock", "--systohc"])?;

    let mut locales = format!("{} UTF-8\n", plan.locale);
    if plan.locale != "en_US.UTF-8" {
        locales.push_str("en_US.UTF-8 UTF-8\n");
    }
    job.write("/etc/locale.gen", 0o644, FileBody::text(locales))?;
    job.chroot(&["locale-gen"])?;
    job.write("/etc/locale.conf", 0o644, FileBody::text(format!("LANG={}\n", plan.locale)))?;
    job.write("/etc/vconsole.conf", 0o644, FileBody::text(format!("KEYMAP={}\n", plan.keymap)))?;

    let host = &plan.hostname;
    job.write("/etc/hostname", 0o644, FileBody::text(format!("{host}\n")))?;
    let hosts = format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {host}.localdomain {host}\n");
    job.write("/etc/hosts", 0o644, FileBody::text(hosts))?;

    let arch_nvidia = ctx.nvidia == NvidiaSetup::ArchOpen;
    if let Some(dropin) = mkinitcpio_dropin(plan.encrypt, arch_nvidia) {
        job.write("/etc/mkinitcpio.conf.d/flux-iso.conf", 0o644, FileBody::text(dropin))?;
    }
    job.chroot(&["mkinitcpio", "-P"])?;
    home_unlock(job)?;
    job.chroot(&["systemctl", "enable", "NetworkManager.service", "fstrim.timer"])
}

/// Encrypted `/home` on its own disk: a random key file on the encrypted root unlocks it at boot
/// (the passphrase keeps working). Any other layout: nothing to do.
fn home_unlock(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let Some(home) = plan.home_disk.clone().filter(|_| plan.encrypt) else {
        return Ok(());
    };
    let Some(pass) = job.secrets.passphrase.clone() else {
        return Err(StepError("home: no passphrase available to add the key file".into()));
    };
    let keyfile = format!("{TARGET}{HOME_KEYFILE}");
    let dir = keyfile.rsplit_once('/').map_or(TARGET, |(d, _)| d).to_string();
    let dev = part(&home, 1);
    job.run("install", &["-d", "-m", "0700", &dir])?;
    // Created empty with mode 0400 first, so the key is never readable by others.
    job.run("install", &["-m", "0400", "/dev/null", &keyfile])?;
    let of = format!("of={keyfile}");
    job.run("dd", &["if=/dev/urandom", &of, "bs=64", "count=1", "iflag=fullblock", "conv=notrunc", "status=none"])?;
    job.run_cmd(Cmd::new("cryptsetup", &["luksAddKey", "--key-file=-", &dev, &keyfile]).stdin(pass))?;
    let uuid = job.uuid(&dev)?;
    job.write("/etc/crypttab", 0o600, FileBody::text(format!("{CRYPTTAB_HOME} UUID={uuid} {HOME_KEYFILE} luks\n")))
}

pub fn users(job: &mut Job) -> StepResult {
    let user = job.ctx.plan.username.clone();
    job.chroot(&["useradd", "-m", "-G", "wheel", "-s", "/bin/bash", &user])?;
    let credentials = Secret::new(format!("{user}:{}\n", job.secrets.password.expose()));
    job.run_cmd(Cmd::new("arch-chroot", &[TARGET, "chpasswd"]).stdin(credentials))?;
    job.chroot(&["passwd", "-l", "root"])?;

    // Validated under a name sudo ignores (it contains a dot) before it takes the real one.
    job.write(SUDOERS_STAGING, 0o440, FileBody::text(SUDOERS_LINE))?;
    if let Err(e) = job.chroot(&["visudo", "-cf", SUDOERS_STAGING]) {
        let _ = job.chroot(&["rm", "-f", SUDOERS_STAGING]);
        return Err(e);
    }
    job.write(SUDOERS, 0o440, FileBody::text(SUDOERS_LINE))?;
    if let Err(e) = job.chroot(&["visudo", "-cf", SUDOERS]) {
        let _ = job.chroot(&["rm", "-f", SUDOERS, SUDOERS_STAGING]);
        return Err(e);
    }
    job.chroot(&["rm", "-f", SUDOERS_STAGING])
}

/// Used by the boot step: the distro's name as the firmware shows it.
pub fn distro_title(d: Distro) -> &'static str {
    d.label()
}
