//! Step 11: boot loader and firmware boot entries.

use crate::engine::TARGET;
use crate::engine::exec::FileBody;
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::layout::{self, MODESET, RootRef, part, root_device};

const DEFAULT_GRUB: &str = "/etc/default/grub";
use crate::plan::Bootloader;
use crate::probe::gpu::NvidiaSetup;

/// The `BootXXXX` numbers of `efibootmgr -v` whose line names one of the erased PARTUUIDs.
pub fn stale_entries(efibootmgr_v: &str, erased: &[String]) -> Vec<String> {
    let mut found = vec![];
    for line in efibootmgr_v.lines() {
        let Some(rest) = line.strip_prefix("Boot") else { continue };
        let num: String = rest.chars().take(4).collect();
        let after = rest[num.len().min(rest.len())..].chars().next();
        if num.len() != 4 || !num.chars().all(|c| c.is_ascii_hexdigit()) || !matches!(after, Some('*' | ' ') | None) {
            continue;
        }
        let lower = line.to_lowercase();
        if erased.iter().any(|u| !u.is_empty() && lower.contains(&u.to_lowercase())) {
            found.push(num);
        }
    }
    found
}

fn forget_erased_entries(job: &mut Job) -> StepResult {
    let listing = match job.output("efibootmgr", &["-v"]) {
        Ok(o) => o,
        Err(e) => {
            job.note(&format!("warning: could not list the firmware boot entries: {}", e.0));
            return Ok(());
        }
    };
    let erased = job.erased_partuuids.clone();
    for num in stale_entries(&listing, &erased) {
        if let Err(e) = job.run("efibootmgr", &["--bootnum", &num, "--delete-bootnum"]) {
            job.note(&format!("warning: could not remove the old boot entry {num}: {}", e.0));
        }
    }
    Ok(())
}

/// The firmware entry for the new ESP (partition 1), named after the distribution.
fn register(job: &mut Job, loader: &str) -> StepResult {
    let label = super::system::distro_title(job.ctx.plan.distro);
    let disk = job.ctx.plan.system_disk.0.clone();
    job.run("efibootmgr", &["--create", "--disk", &disk, "--part", "1", "--label", label, "--loader", loader])
}

pub fn bootloader(job: &mut Job) -> StepResult {
    forget_erased_entries(job)?;
    match job.ctx.plan.bootloader {
        Bootloader::SystemdBoot => systemd_boot(job),
        Bootloader::Grub => grub(job),
    }
}

fn modeset(job: &Job) -> bool {
    job.ctx.nvidia == NvidiaSetup::ArchOpen
}

fn systemd_boot(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let root_dev = if plan.encrypt { part(&plan.system_disk, 2) } else { root_device(plan) };
    let uuid = job.uuid(&root_dev)?;
    let root = if job.ctx.plan.encrypt { RootRef::Luks(uuid) } else { RootRef::Uuid(uuid) };
    let plan = &job.ctx.plan;
    let options = layout::cmdline(plan.filesystem, &root, modeset(job));
    let id = plan.distro.id();
    let kernel = crate::distro::kernel(plan.distro);
    let title = plan.distro.label();

    job.chroot(&["bootctl", "install", "--variables=no"])?;
    register(job, "\\EFI\\systemd\\systemd-bootx64.efi")?;
    let loader = format!("default {id}.conf\ntimeout 3\nconsole-mode max\neditor no\n");
    job.write("/boot/loader/loader.conf", 0o644, FileBody::text(loader))?;
    let entry =
        format!("title   {title}\nlinux   /vmlinuz-{kernel}\ninitrd  /initramfs-{kernel}.img\noptions {options}\n");
    job.write(&format!("/boot/loader/entries/{id}.conf"), 0o644, FileBody::text(entry))
}

fn grub(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let luks = if plan.encrypt { Some(job.uuid(&part(&plan.system_disk, 2))?) } else { None };
    let line = layout::grub_cmdline_linux(luks.as_deref(), modeset(job));
    // Checked before anything is installed: the line goes into a sed expression and a double-quoted shell value.
    if line.contains(['"', '|', '\\', '&']) {
        return Err(StepError(format!("unexpected character in the GRUB command line: {line}")));
    }
    if line.contains(MODESET) {
        job.note("NVIDIA: nvidia_drm.modeset=1 added to the GRUB command line.");
    }
    job.chroot(&[
        "grub-install",
        "--target=x86_64-efi",
        "--efi-directory=/boot",
        "--bootloader-id=GRUB",
        "--no-nvram",
    ])?;
    // The fallback \EFI\BOOT\BOOTX64.EFI, for firmware that drops or ignores the entry created below.
    job.chroot(&["grub-install", "--target=x86_64-efi", "--efi-directory=/boot", "--removable"])?;
    register(job, "\\EFI\\GRUB\\grubx64.efi")?;
    let sed = format!("s|^GRUB_CMDLINE_LINUX=.*|GRUB_CMDLINE_LINUX=\"{line}\"|");
    job.chroot(&["sed", "-i", "-e", &sed, DEFAULT_GRUB])?;
    ensure_cmdline(job, &line)?;
    job.chroot(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"])
}

/// Real mode: `sed` changes nothing when the file has no `GRUB_CMDLINE_LINUX=` line, and then an encrypted root
/// never unlocks. Reads the file back and appends the line when it is missing (a later assignment wins).
fn ensure_cmdline(job: &mut Job, line: &str) -> StepResult {
    if job.sim() {
        return Ok(());
    }
    let path = format!("{TARGET}{DEFAULT_GRUB}");
    let wanted = format!("GRUB_CMDLINE_LINUX=\"{line}\"");
    let Some(mut text) = job.read(&path) else {
        return Err(StepError(format!("could not read {path} back after editing it")));
    };
    if text.lines().any(|l| l == wanted) {
        return Ok(());
    }
    job.note(&format!("warning: {path} had no GRUB_CMDLINE_LINUX line for the edit; appending it."));
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&wanted);
    text.push('\n');
    job.write(DEFAULT_GRUB, 0o644, FileBody::text(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "BootCurrent: 0001\nBootOrder: 0001,0003\n\
Boot0001* Arch Linux\tHD(1,GPT,0A1B2C3D-0000-4000-8000-000000000001,0x800,0x200000)/File(\\EFI\\systemd\\systemd-bootx64.efi)\n\
Boot0003* Windows\tHD(1,GPT,FFEE0000-0000-4000-8000-000000000002,0x800,0x200000)/File(\\EFI\\Microsoft\\bootmgfw.efi)\n";

    #[test]
    fn stale_entries_match_erased_partuuids_only() {
        assert_eq!(stale_entries(LISTING, &["0a1b2c3d-0000-4000-8000-000000000001".to_string()]), ["0001"]);
        assert!(stale_entries(LISTING, &[]).is_empty());
        assert!(stale_entries(LISTING, &["ffff".to_string()]).is_empty());
        // BootCurrent / BootOrder never count as entries.
        assert!(stale_entries("BootCurrent: 0001\nBootOrder: 0001\n", &["0001".to_string()]).is_empty());
    }
}
