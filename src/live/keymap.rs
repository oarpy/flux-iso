//! The keyboard on the live ISO: `loadkeys` for the console, and the XKB layout cage needs.

use super::{Live, Session, XKB_FILE};
use crate::engine::steps::keyboard as engine_kbd;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

const MAP: &str = "usr/share/systemd/kbd-model-map";

/// The XKB settings of a console keymap; empty strings mean "none".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xkb {
    pub layout: String,
    pub model: String,
    pub variant: String,
    pub options: String,
}

impl Xkb {
    /// The `XKB_DEFAULT_*` variables the launcher gives cage (`xkb.env`).
    pub fn env(&self) -> String {
        format!(
            "XKB_DEFAULT_LAYOUT={}\nXKB_DEFAULT_MODEL={}\nXKB_DEFAULT_VARIANT={}\nXKB_DEFAULT_OPTIONS={}\n",
            self.layout, self.model, self.variant, self.options
        )
    }
}

fn safe(v: &str) -> bool {
    v.chars().all(|c| c.is_ascii_alphanumeric() || "_,:()+.-".contains(c))
}

/// The XKB settings for `keymap` from systemd's `kbd-model-map`. The parser is the engine's
/// (`engine::steps::keyboard::xkb_for`); this adds the character check, since the values end up in a
/// file the launcher reads. `None` when the keymap is unknown or a value has a character outside the set.
pub fn xkb_for(kbd_model_map: &str, keymap: &str) -> Option<Xkb> {
    let x = engine_kbd::xkb_for(kbd_model_map, keymap)?;
    let out = Xkb {
        layout: x.layout,
        model: x.model,
        variant: x.variant.unwrap_or_default(),
        options: x.options.unwrap_or_default(),
    };
    [&out.layout, &out.model, &out.variant, &out.options].iter().all(|v| safe(v)).then_some(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapApplied {
    /// Nothing more to do: the console has the keymap, or cage already runs with the layout.
    Unchanged,
    /// `xkb.env` is written: cage must restart.
    Relaunch,
    Failed(String),
}

impl Live {
    /// Applies the keymap chosen in step 2 to this live session.
    pub fn apply_keymap(&self, keymap: &str, env: &dyn Fn(&str) -> Option<String>) -> KeymapApplied {
        let loaded = self.runner.output("loadkeys", &[keymap]);
        if self.session == Session::Console {
            return match loaded {
                Ok(_) => KeymapApplied::Unchanged,
                Err(e) => KeymapApplied::Failed(e.to_string()),
            };
        }
        // On cage the VT is hidden: a failing loadkeys does not matter.
        let none = || KeymapApplied::Failed(format!("no graphical layout for {keymap}"));
        let Ok(map) = std::fs::read_to_string(self.root.join(MAP)) else { return none() };
        let Some(x) = xkb_for(&map, keymap) else { return none() };
        let var = |k: &str| env(k).unwrap_or_default();
        if var("XKB_DEFAULT_LAYOUT") == x.layout
            && var("XKB_DEFAULT_MODEL") == x.model
            && var("XKB_DEFAULT_VARIANT") == x.variant
            && var("XKB_DEFAULT_OPTIONS") == x.options
        {
            return KeymapApplied::Unchanged;
        }
        match self.write_xkb(&x) {
            Ok(()) => KeymapApplied::Relaunch,
            Err(e) => KeymapApplied::Failed(e.to_string()),
        }
    }

    fn write_xkb(&self, x: &Xkb) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.run_dir)?;
        let tmp = self.run_dir.join(format!(".{XKB_FILE}.tmp"));
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        f.write_all(x.env().as_bytes())?;
        std::fs::rename(&tmp, self.run_dir.join(XKB_FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Runner;
    use std::cell::RefCell;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::rc::Rc;

    const MAP: &str = include_str!("../../tests/fixtures/root/usr/share/systemd/kbd-model-map");

    #[derive(Default)]
    struct Rec {
        calls: Rc<RefCell<Vec<String>>>,
        fail: Option<String>,
    }

    impl Runner for Rec {
        fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
            let key = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
            self.calls.borrow_mut().push(key.clone());
            if self.fail.as_deref() == Some(key.as_str()) {
                return Err(io::Error::other("no such keymap"));
            }
            Ok(String::new())
        }

        fn online(&self) -> bool {
            true
        }
    }

    fn live(session: Session, dir: &Path, rec: Rec) -> Live {
        let root = dir.join("root");
        let map = root.join(super::MAP);
        std::fs::create_dir_all(map.parent().unwrap()).unwrap();
        std::fs::write(map, MAP).unwrap();
        Live::new(session, root, dir.join("run"), Box::new(rec))
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn xkb_for_reads_the_table() {
        let x = xkb_for(MAP, "la-latin1").unwrap();
        assert_eq!(
            (&*x.layout, &*x.model, &*x.variant, &*x.options),
            ("latam", "pc105", "", "terminate:ctrl_alt_bksp")
        );
        assert_eq!(xkb_for(MAP, "us").unwrap().model, "pc105+inet");
        assert_eq!(xkb_for(MAP, "zz"), None);
    }

    #[test]
    fn five_and_six_columns_parse_the_same() {
        let five = "de-latin1\tde\tpc105\t-\tterminate:ctrl_alt_bksp\n";
        let six = "de-latin1\tde\tpc105\t-\tterminate:ctrl_alt_bksp\tde_DE\n";
        assert!(xkb_for(five, "de-latin1").is_some());
        assert_eq!(xkb_for(five, "de-latin1"), xkb_for(six, "de-latin1"));
    }

    #[test]
    fn odd_characters_are_refused() {
        assert_eq!(xkb_for("bad\tus;rm\tpc105\t-\t-\n", "bad"), None);
        assert_eq!(xkb_for("bad\tus\tpc105\t$(x)\t-\n", "bad"), None);
    }

    #[test]
    fn env_text_is_exact() {
        assert_eq!(
            xkb_for(MAP, "la-latin1").unwrap().env(),
            "XKB_DEFAULT_LAYOUT=latam\nXKB_DEFAULT_MODEL=pc105\nXKB_DEFAULT_VARIANT=\nXKB_DEFAULT_OPTIONS=terminate:ctrl_alt_bksp\n"
        );
    }

    #[test]
    fn console_runs_loadkeys_only() {
        let t = tempfile::tempdir().unwrap();
        let rec = Rec::default();
        let calls = rec.calls.clone();
        let l = live(Session::Console, t.path(), rec);
        assert_eq!(l.apply_keymap("la-latin1", &no_env), KeymapApplied::Unchanged);
        assert_eq!(*calls.borrow(), ["loadkeys la-latin1"]);
        assert!(!t.path().join("run/xkb.env").exists());
    }

    #[test]
    fn console_loadkeys_failure_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let rec = Rec { fail: Some("loadkeys la-latin1".into()), ..Rec::default() };
        let l = live(Session::Console, t.path(), rec);
        assert_eq!(l.apply_keymap("la-latin1", &no_env), KeymapApplied::Failed("no such keymap".into()));
    }

    #[test]
    fn cage_relaunches_when_the_layout_differs() {
        let t = tempfile::tempdir().unwrap();
        let l = live(Session::Cage, t.path(), Rec::default());
        let env = |k: &str| (k == "XKB_DEFAULT_LAYOUT").then(|| "us".to_string());
        assert_eq!(l.apply_keymap("la-latin1", &env), KeymapApplied::Relaunch);
        let file = t.path().join("run/xkb.env");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), xkb_for(MAP, "la-latin1").unwrap().env());
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644);
    }

    #[test]
    fn cage_with_the_layout_already_set_is_unchanged() {
        let t = tempfile::tempdir().unwrap();
        let rec = Rec { fail: Some("loadkeys la-latin1".into()), ..Rec::default() };
        let l = live(Session::Cage, t.path(), rec);
        let env = |k: &str| match k {
            "XKB_DEFAULT_LAYOUT" => Some("latam".to_string()),
            "XKB_DEFAULT_MODEL" => Some("pc105".to_string()),
            "XKB_DEFAULT_OPTIONS" => Some("terminate:ctrl_alt_bksp".to_string()),
            _ => None,
        };
        assert_eq!(l.apply_keymap("la-latin1", &env), KeymapApplied::Unchanged);
        assert!(!t.path().join("run/xkb.env").exists());
    }

    #[test]
    fn cage_without_a_graphical_layout_fails() {
        let t = tempfile::tempdir().unwrap();
        let l = live(Session::Cage, t.path(), Rec::default());
        assert_eq!(l.apply_keymap("zz", &no_env), KeymapApplied::Failed("no graphical layout for zz".into()));
    }
}
