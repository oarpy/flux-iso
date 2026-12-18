//! Partition, encrypt, format and mount: only the plan's disks, by stable id.

use crate::engine::exec::Cmd;
use crate::engine::job::{Job, StepError, StepResult};
use crate::engine::layout::{btrfs_subvolumes, end_spec, home_device, part, root_device};
use crate::engine::{BTRFS_OPTS, ESP_MIB, LUKS_HOME, LUKS_ROOT, TARGET};
use crate::plan::{DiskId, Filesystem};
use std::time::Duration;

/// Real mode: how often `partprobe` is tried before the step fails.
const PARTPROBE_TRIES: usize = 3;

/// Real mode: the disk's link must still lead to the device the inventory (and so the user) saw.
fn check_link(job: &Job, disk: &DiskId) -> StepResult {
    let Some(inv) = job.ctx.inventory.as_ref() else {
        return Err(StepError("no disk inventory to check the disk against; nothing was erased".into()));
    };
    let Some(want) = inv.disks.iter().find(|d| d.id == *disk).map(|d| d.dev.clone()) else {
        return Err(StepError(format!("{} is not a disk of this machine; nothing was erased", disk.0)));
    };
    match job.resolve(&disk.0) {
        Some(got) if got == want => Ok(()),
        got => Err(StepError(format!(
            "{} leads to {} but the disk shown was {}; nothing was erased",
            disk.0,
            got.map_or_else(|| "nothing".to_string(), |p| p.display().to_string()),
            want.display()
        ))),
    }
}

fn wipe(job: &mut Job, disk: &DiskId) -> StepResult {
    if !job.sim() {
        check_link(job, disk)?;
    }
    // Remember what is about to disappear (boot entries of the old system are cleaned up by PARTUUID).
    let listed = job.output("lsblk", &["-nro", "PARTUUID", &disk.0])?;
    for id in listed.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()) {
        if !job.erased_partuuids.contains(&id) {
            job.erased_partuuids.push(id);
        }
    }
    job.run("wipefs", &["--all", "--force", &disk.0])?;
    job.run("sgdisk", &["--zap-all", &disk.0])
}

/// Makes the kernel take the new table. In real mode `partprobe` is retried and then fails the step, and the kernel
/// must list exactly `expected` partitions: otherwise the old partitions (and their `-partN` links) are still there,
/// and formatting would write at their offsets.
fn settle(job: &mut Job, disk: &DiskId, expected: usize) -> StepResult {
    let tries = if job.sim() { 1 } else { PARTPROBE_TRIES };
    let mut failed = false;
    for attempt in 1..=tries {
        match job.run("partprobe", &[&disk.0]) {
            Ok(()) => {
                failed = false;
                break;
            }
            Err(e) => {
                job.note(&format!("warning: partprobe failed (try {attempt} of {tries}): {}", e.0));
                failed = true;
                if attempt < tries {
                    let _ = job.run("udevadm", &["settle"]);
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }
    if failed {
        if !job.sim() {
            return Err(StepError(format!(
                "partprobe failed {tries} times: the kernel kept the old partitions of {}; \
                 reboot the live system and try again",
                disk.0
            )));
        }
        job.note("Simulation: continuing despite the partprobe failure.");
    }
    let _ = job.run("udevadm", &["settle"]);
    let types = job.output("lsblk", &["-nro", "TYPE", &disk.0])?;
    let found = types.lines().filter(|l| l.trim() == "part").count();
    if !job.sim() && found != expected {
        return Err(StepError(format!(
            "the kernel lists {found} partitions on {} instead of the {expected} just created; \
             reboot the live system and try again",
            disk.0
        )));
    }
    Ok(())
}

pub fn partition(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let type_code = if plan.encrypt { "8309" } else { "8300" };
    let sys = plan.system_disk.clone();

    wipe(job, &sys)?;
    let esp = format!("--new=1:0:+{ESP_MIB}M");
    let root = format!("--new=2:0:{}", end_spec(plan.root_size_gib));
    let root_type = format!("--typecode=2:{type_code}");
    job.run(
        "sgdisk",
        &[&esp, "--typecode=1:ef00", "--change-name=1:EFI", &root, &root_type, "--change-name=2:root", &sys.0],
    )?;
    settle(job, &sys, 2)?;
    job.wait_for(&part(&sys, 1))?;
    job.wait_for(&part(&sys, 2))?;

    if let Some(home) = plan.home_disk.clone() {
        wipe(job, &home)?;
        let new = format!("--new=1:0:{}", end_spec(plan.home_size_gib));
        let typecode = format!("--typecode=1:{type_code}");
        job.run("sgdisk", &[&new, &typecode, "--change-name=1:home", &home.0])?;
        settle(job, &home, 1)?;
        job.wait_for(&part(&home, 1))?;
    }
    Ok(())
}

pub fn encrypt(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    if !plan.encrypt {
        job.note("Encryption not requested.");
        return Ok(());
    }
    let Some(pass) = job.secrets.passphrase.clone() else {
        return Err(StepError("encryption requested but no passphrase is available".into()));
    };
    let mut targets = vec![(part(&plan.system_disk, 2), LUKS_ROOT)];
    if let Some(home) = &plan.home_disk {
        targets.push((part(home, 1), LUKS_HOME));
    }
    for (dev, name) in targets {
        job.run_cmd(
            Cmd::new("cryptsetup", &["luksFormat", "--type", "luks2", "--batch-mode", "--key-file=-", &dev])
                .stdin(pass.clone()),
        )?;
        job.run_cmd(Cmd::new("cryptsetup", &["open", "--key-file=-", &dev, name]).stdin(pass.clone()))?;
        job.opened.push(name);
        job.wait_for(&format!("/dev/mapper/{name}"))?;
    }
    Ok(())
}

fn mkfs(job: &mut Job, label: &str, dev: &str) -> StepResult {
    match job.ctx.plan.filesystem {
        Filesystem::Btrfs => job.run("mkfs.btrfs", &["-f", "-L", label, dev]),
        Filesystem::Ext4 => job.run("mkfs.ext4", &["-F", "-L", label, dev]),
    }
}

pub fn format(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let esp = part(&plan.system_disk, 1);
    let root = root_device(plan);
    let home = home_device(plan);
    job.run("mkfs.fat", &["-F", "32", "-n", "EFI", &esp])?;
    mkfs(job, "root", &root)?;
    if let Some(home) = home {
        mkfs(job, "home", &home)?;
    }
    Ok(())
}

pub fn mount(job: &mut Job) -> StepResult {
    let plan = &job.ctx.plan;
    let root = root_device(plan);
    let home = home_device(plan);
    let esp = part(&plan.system_disk, 1);
    let btrfs = plan.filesystem == Filesystem::Btrfs;

    job.run("mount", &[&root, TARGET])?;
    job.mounted = true;
    if btrfs {
        let subvolumes = btrfs_subvolumes(home.is_some());
        for (name, _) in &subvolumes {
            job.run("btrfs", &["subvolume", "create", &format!("{TARGET}/{name}")])?;
        }
        job.run("umount", &[TARGET])?;
        for (name, point) in &subvolumes {
            let opts = format!("subvol={name},{BTRFS_OPTS}");
            let at = format!("{TARGET}{}", point.trim_end_matches('/'));
            job.run("mount", &["--mkdir", "-o", &opts, &root, &at])?;
        }
    }
    job.run("mount", &["--mkdir", "-o", "fmask=0077,dmask=0077", &esp, &format!("{TARGET}/boot")])?;
    if let Some(home) = home {
        let at = format!("{TARGET}/home");
        if btrfs {
            job.run("mount", &["--mkdir", "-o", BTRFS_OPTS, &home, &at])?;
        } else {
            job.run("mount", &["--mkdir", &home, &at])?;
        }
    }
    Ok(())
}
