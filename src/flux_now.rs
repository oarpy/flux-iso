//! "Install Flux now", from the final screen: Flux's own installer, run as the new user inside the installed
//! system before its first boot. The first boot stays the fallback: it finds Flux's version file and goes straight
//! to the login screen, or runs the installer itself when it is missing.

use std::path::{Path, PathBuf};

/// Where the Flux step left Flux's installer, in the user's home.
pub const INSTALLER_REL: &str = ".cache/flux-installer/install/install.sh";
/// Moves the Flux copy the ISO brought to Flux's latest release (installed in the target by the Flux step).
pub const FETCH_SCRIPT: &str = "/usr/local/bin/flux-firstboot";
/// What Flux's installer writes once Flux is installed (the first boot checks the same file).
pub const VERSION_REL: &str = ".local/state/flux/version";
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/bin";

/// The kernel the new system boots: the first module tree under `target` that holds one.
pub fn target_kernel(target: &Path) -> Option<String> {
    let mut found: Vec<String> = std::fs::read_dir(target.join("usr/lib/modules"))
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.path().join("vmlinuz").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Whether Flux's installer finished: quitting it also exits 0, only its version file proves an install.
pub fn installed(target: &Path, user: &str) -> bool {
    home(target, user).join(VERSION_REL).is_file()
}

fn home(root: &Path, user: &str) -> PathBuf {
    root.join("home").join(user)
}

/// `arch-chroot` into the target, then `runuser` to the user, with a clean environment.
fn as_user(target: &Path, user: &str, locale: &str, term: &str) -> Vec<String> {
    let home = home(Path::new("/"), user);
    vec![
        "arch-chroot".into(),
        target.display().to_string(),
        "runuser".into(),
        "-u".into(),
        user.into(),
        "--".into(),
        "env".into(),
        "-i".into(),
        format!("--chdir={}", home.display()),
        format!("HOME={}", home.display()),
        format!("USER={user}"),
        format!("LOGNAME={user}"),
        "SHELL=/bin/bash".into(),
        format!("TERM={term}"),
        format!("LANG={locale}"),
        format!("PATH={PATH}"),
    ]
}

/// The command line that moves Flux to its latest release before the installer runs. When it fails, the version
/// on the ISO is installed.
pub fn fetch_command(target: &Path, user: &str, locale: &str, term: &str) -> Vec<String> {
    let mut args = as_user(target, user, locale, term);
    args.extend([FETCH_SCRIPT, "--fetch"].map(String::from));
    args
}

/// The command line of Flux's installer, as the user in the target.
///
/// `FLUX_CHROOT=1` tells Flux's installer that nothing runs yet (services are only enabled, there is no computer
/// to restart from it) and `FLUX_KERNEL_RELEASE` names the kernel the new system will boot, not the live one.
pub fn command(target: &Path, user: &str, locale: &str, kernel: Option<&str>, term: &str) -> Vec<String> {
    let home = home(Path::new("/"), user);
    let mut args = as_user(target, user, locale, term);
    args.push("FLUX_CHROOT=1".into());
    if let Some(k) = kernel {
        args.push(format!("FLUX_KERNEL_RELEASE={k}"));
    }
    args.extend(["bash".into(), home.join(INSTALLER_REL).display().to_string()]);
    args
}

/// Processes still running inside `target` (their root is it): a background job Flux's installer left behind
/// would keep the new system busy and its unmount would fail.
pub fn stragglers(proc_dir: &Path, target: &Path) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(proc_dir) else { return vec![] };
    let mut pids: Vec<u32> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok().map(|pid| (pid, e.path())))
        .filter(|(_, path)| std::fs::read_link(path.join("root")).is_ok_and(|r| r == target))
        .map(|(pid, _)| pid)
        .collect();
    pids.sort_unstable();
    pids
}

fn signal(sig: &str, pids: &[u32]) {
    if pids.is_empty() {
        return;
    }
    let mut cmd = std::process::Command::new("kill");
    cmd.arg(format!("-{sig}")).args(pids.iter().map(u32::to_string));
    let _ = cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

/// Ends what is left inside `target`: TERM, two seconds, then KILL.
fn end_stragglers(target: &Path) {
    let proc_dir = Path::new("/proc");
    signal("TERM", &stragglers(proc_dir, target));
    for _ in 0..20 {
        if stragglers(proc_dir, target).is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    signal("KILL", &stragglers(proc_dir, target));
}

/// Runs Flux's installer on this terminal (the caller has given it back) and says whether Flux got installed.
/// When the installer could not even run, `pause` is shown and Enter waited for, so its error can be read.
pub fn run(target: &Path, user: &str, locale: &str, pause: &str) -> bool {
    let term = std::env::var("TERM").unwrap_or_else(|_| "linux".into());
    // Not fatal: without the latest release, the version on the ISO is installed (it says so on this terminal).
    let fetch = fetch_command(target, user, locale, &term);
    if let Err(e) = std::process::Command::new(&fetch[0]).args(&fetch[1..]).status() {
        eprintln!("flux-iso: {}: {e}", fetch[0]);
    }
    let args = command(target, user, locale, target_kernel(target).as_deref(), &term);
    let status = std::process::Command::new(&args[0]).args(&args[1..]).status();
    end_stragglers(target);
    let ok = status.as_ref().is_ok_and(|s| s.success());
    if !ok {
        if let Err(e) = &status {
            eprintln!("flux-iso: {}: {e}", args[0]);
        }
        println!("\n{pause}");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    installed(target, user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_runs_the_installer_as_the_user_in_the_target() {
        let args = command(Path::new("/mnt"), "adrao", "es_AR.UTF-8", Some("6.18.2-2-cachyos"), "foot");
        assert_eq!(&args[..6], ["arch-chroot", "/mnt", "runuser", "-u", "adrao", "--"]);
        assert_eq!(&args[6..9], ["env", "-i", "--chdir=/home/adrao"]);
        for kv in [
            "HOME=/home/adrao",
            "USER=adrao",
            "LOGNAME=adrao",
            "TERM=foot",
            "LANG=es_AR.UTF-8",
            "FLUX_CHROOT=1",
            "FLUX_KERNEL_RELEASE=6.18.2-2-cachyos",
        ] {
            assert!(args.iter().any(|a| a == kv), "{kv} missing in {args:?}");
        }
        assert_eq!(args[args.len() - 2..], ["bash", "/home/adrao/.cache/flux-installer/install/install.sh"]);
        let without = command(Path::new("/mnt"), "adrao", "en_US.UTF-8", None, "linux");
        assert!(!without.iter().any(|a| a.starts_with("FLUX_KERNEL_RELEASE")), "{without:?}");
    }

    #[test]
    fn the_fetch_runs_as_the_user_in_the_target_before_the_installer() {
        let args = fetch_command(Path::new("/mnt"), "adrao", "es_AR.UTF-8", "foot");
        assert_eq!(&args[..6], ["arch-chroot", "/mnt", "runuser", "-u", "adrao", "--"]);
        assert_eq!(&args[6..9], ["env", "-i", "--chdir=/home/adrao"]);
        for kv in ["HOME=/home/adrao", "USER=adrao", "TERM=foot", "LANG=es_AR.UTF-8"] {
            assert!(args.iter().any(|a| a == kv), "{kv} missing in {args:?}");
        }
        assert_eq!(args[args.len() - 2..], ["/usr/local/bin/flux-firstboot", "--fetch"]);
        assert!(!args.iter().any(|a| a.starts_with("FLUX_CHROOT")), "{args:?}");
        let install = command(Path::new("/mnt"), "adrao", "es_AR.UTF-8", None, "foot");
        assert_eq!(args[..args.len() - 2], install[..args.len() - 2], "same user and environment as the installer");
    }

    #[test]
    fn the_target_kernel_is_the_one_with_an_image() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(target_kernel(dir.path()), None);
        let mods = dir.path().join("usr/lib/modules");
        std::fs::create_dir_all(mods.join("6.1.0-extramodules")).unwrap();
        std::fs::create_dir_all(mods.join("6.18.2-2-cachyos")).unwrap();
        assert_eq!(target_kernel(dir.path()), None);
        std::fs::write(mods.join("6.18.2-2-cachyos/vmlinuz"), "").unwrap();
        assert_eq!(target_kernel(dir.path()).as_deref(), Some("6.18.2-2-cachyos"));
    }

    #[test]
    fn only_the_version_file_proves_an_install() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed(dir.path(), "adrao"));
        let state = dir.path().join("home/adrao/.local/state/flux");
        std::fs::create_dir_all(&state).unwrap();
        assert!(!installed(dir.path(), "adrao"));
        std::fs::write(state.join("version"), "2.4.0\n").unwrap();
        assert!(installed(dir.path(), "adrao"));
        assert!(!installed(dir.path(), "otro"));
    }

    #[test]
    fn stragglers_are_the_processes_rooted_in_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let proc_dir = dir.path();
        for (pid, root) in [("12", "/mnt"), ("7", "/mnt"), ("30", "/"), ("self", "/mnt")] {
            std::fs::create_dir(proc_dir.join(pid)).unwrap();
            std::os::unix::fs::symlink(root, proc_dir.join(pid).join("root")).unwrap();
        }
        std::fs::create_dir(proc_dir.join("41")).unwrap();
        assert_eq!(stragglers(proc_dir, Path::new("/mnt")), [7, 12]);
        assert_eq!(stragglers(&proc_dir.join("missing"), Path::new("/mnt")), Vec::<u32>::new());
    }
}
