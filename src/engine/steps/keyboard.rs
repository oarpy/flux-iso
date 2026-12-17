//! Step 12: keyboard layout of graphical sessions (XKB, from systemd's `kbd-model-map`).

use crate::engine::exec::FileBody;
use crate::engine::job::{Job, StepResult};

const MAP_IN_TARGET: &str = "/mnt/usr/share/systemd/kbd-model-map";
const MAP_LIVE: &str = "/usr/share/systemd/kbd-model-map";
const XORG_FILE: &str = "/etc/X11/xorg.conf.d/00-keyboard.conf";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xkb {
    pub layout: String,
    pub model: String,
    pub variant: Option<String>,
    pub options: Option<String>,
}

/// The XKB settings of the console keymap `keymap`; `-` in the table means "none".
pub fn xkb_for(map: &str, keymap: &str) -> Option<Xkb> {
    let opt = |s: Option<&str>| s.filter(|v| *v != "-").map(String::from);
    map.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).find_map(|line| {
        let mut f = line.split_whitespace();
        if f.next()? != keymap {
            return None;
        }
        let layout = f.next()?.to_string();
        let model = opt(f.next()).unwrap_or_default();
        let variant = opt(f.next());
        let options = opt(f.next());
        Some(Xkb { layout, model, variant, options })
    })
}

/// The Xorg `InputClass` file, in the format systemd-localed writes.
pub fn xorg_conf(x: &Xkb) -> String {
    let mut s = String::from(
        "# Keyboard layout chosen in flux-iso, in the format systemd-localed writes.\n\
# Change it with: localectl set-x11-keymap <layout>\n\
Section \"InputClass\"\n        Identifier \"system-keyboard\"\n        MatchIsKeyboard \"on\"\n",
    );
    let mut opt = |name: &str, v: &str| s.push_str(&format!("        Option \"{name}\" \"{v}\"\n"));
    opt("XkbLayout", &x.layout);
    if !x.model.is_empty() {
        opt("XkbModel", &x.model);
    }
    if let Some(v) = &x.variant {
        opt("XkbVariant", v);
    }
    if let Some(o) = &x.options {
        opt("XkbOptions", o);
    }
    s.push_str("EndSection\n");
    s
}

pub fn keyboard(job: &mut Job) -> StepResult {
    let keymap = job.ctx.plan.keymap.clone();
    let map = job.read(MAP_IN_TARGET).or_else(|| if job.sim() { job.read(MAP_LIVE) } else { None });
    let Some(x) = map.as_deref().and_then(|m| xkb_for(m, &keymap)) else {
        job.note(&format!(
            "warning: no graphical keyboard layout known for {keymap}: graphical sessions will use their default."
        ));
        return Ok(());
    };
    job.write(XORG_FILE, 0o644, FileBody::text(xorg_conf(&x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = include_str!("../../../tests/fixtures/root/usr/share/systemd/kbd-model-map");

    #[test]
    fn la_latin1_maps_to_latam() {
        assert_eq!(
            xkb_for(MAP, "la-latin1"),
            Some(Xkb {
                layout: "latam".into(),
                model: "pc105".into(),
                variant: None,
                options: Some("terminate:ctrl_alt_bksp".into())
            })
        );
        assert_eq!(xkb_for(MAP, "us").unwrap().model, "pc105+inet");
        assert_eq!(xkb_for(MAP, "nope"), None);
    }

    #[test]
    fn xorg_file_skips_empty_values() {
        let conf = xorg_conf(&xkb_for(MAP, "la-latin1").unwrap());
        assert!(conf.starts_with(
            "# Keyboard layout chosen in flux-iso, in the format systemd-localed writes.\n# Change it with"
        ));
        assert!(conf.contains("Option \"XkbLayout\" \"latam\"") && conf.contains("Option \"XkbModel\" \"pc105\""));
        assert!(!conf.contains("XkbVariant") && conf.ends_with("EndSection\n"));
    }
}
