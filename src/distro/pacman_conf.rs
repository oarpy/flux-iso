//! Rewriting `pacman.conf` text (port of `omi::pacman::with_repos` / `with_architecture`).

pub const BEGIN: &str = "# BEGIN flux-iso repositories";
pub const END: &str = "# END flux-iso repositories";

fn section(line: &str) -> Option<&str> {
    let inner = line.trim_end().strip_prefix('[')?.strip_suffix(']')?;
    (!inner.is_empty() && !inner.contains(']')).then_some(inner)
}

fn is_architecture(line: &str) -> bool {
    let l = line.trim_start();
    let l = l.strip_prefix('#').unwrap_or(l).trim_start();
    l.strip_prefix("Architecture").is_some_and(|r| r.trim_start().starts_with('='))
}

/// Puts `block` between the markers right before the first `[core]`; an earlier block is replaced.
pub fn with_repos(conf: &str, block: &str) -> Result<String, String> {
    let mut out = String::new();
    let (mut inserted, mut skipping, mut after_block) = (false, false, false);
    for line in conf.lines() {
        if line.starts_with(BEGIN) {
            skipping = true;
            continue;
        }
        if skipping {
            if line.starts_with(END) {
                skipping = false;
                after_block = true;
            }
            continue;
        }
        if after_block {
            after_block = false;
            if line.is_empty() {
                continue;
            }
        }
        if !inserted && line.trim_end() == "[core]" {
            out.push_str(&format!("{BEGIN}\n{}\n{END}\n\n", block.trim_end_matches('\n')));
            inserted = true;
        }
        out.push_str(line);
        out.push('\n');
    }
    if inserted { Ok(out) } else { Err("pacman: no [core] section found".into()) }
}

/// Sets `Architecture` in `[options]` (first line, commented or not); adds it after `[options]` when absent.
pub fn with_architecture(conf: &str, arch: &str) -> Result<String, String> {
    let mut current = None;
    let mut has_option = false;
    for line in conf.lines() {
        if let Some(s) = section(line) {
            current = Some(s);
        } else if current == Some("options") && is_architecture(line) {
            has_option = true;
        }
    }
    let mut out = String::new();
    let (mut current, mut has_options, mut set) = (None, false, false);
    for line in conf.lines() {
        if let Some(s) = section(line) {
            current = Some(s);
            out.push_str(line);
            out.push('\n');
            if s == "options" {
                has_options = true;
                if !has_option && !set {
                    out.push_str(&format!("Architecture = {arch}\n"));
                    set = true;
                }
            }
            continue;
        }
        if current == Some("options") && is_architecture(line) && !set {
            out.push_str(&format!("Architecture = {arch}\n"));
            set = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if has_options { Ok(out) } else { Err("pacman: no [options] section found".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str = include_str!("../../tests/fixtures/root/etc/pacman.conf");

    #[test]
    fn repos_go_before_core() {
        let out = with_repos(CONF, "[a]\nInclude = x\n").unwrap();
        assert!(out.contains(&format!("{BEGIN}\n[a]\nInclude = x\n{END}\n\n[core]\n")));
    }

    #[test]
    fn repos_twice_replaces() {
        let once = with_repos(CONF, "[a]\n").unwrap();
        let twice = with_repos(&once, "[b]\n").unwrap();
        assert_eq!(twice.matches(BEGIN).count(), 1);
        assert!(twice.contains("[b]") && !twice.contains("[a]"));
        assert!(!twice.contains("\n\n\n"));
        assert_eq!(twice, with_repos(CONF, "[b]\n").unwrap());
    }

    #[test]
    fn repos_need_core() {
        assert!(with_repos("[options]\n[extra]\n", "[a]").is_err());
    }

    #[test]
    fn architecture_replaces_first_in_options() {
        let out = with_architecture(CONF, "x86_64 x86_64_v3").unwrap();
        assert!(out.contains("Architecture = x86_64 x86_64_v3\n") && !out.contains("Architecture = auto"));
        let only_commented = "[options]\n#Architecture = auto\n[core]\n";
        assert_eq!(with_architecture(only_commented, "auto").unwrap(), "[options]\nArchitecture = auto\n[core]\n");
    }

    #[test]
    fn architecture_added_when_absent_and_other_sections_alone() {
        let conf = "[options]\nHoldPkg = x\n[core]\nArchitecture = foo\n";
        assert_eq!(
            with_architecture(conf, "auto").unwrap(),
            "[options]\nArchitecture = auto\nHoldPkg = x\n[core]\nArchitecture = foo\n"
        );
        let conf = "[options]\n[core]\nArchitecture = foo\n";
        assert!(with_architecture(conf, "auto").unwrap().ends_with("[core]\nArchitecture = foo\n"));
        assert!(with_architecture("[core]\n", "auto").is_err());
    }
}
