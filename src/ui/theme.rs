//! Flux palette and colour-depth handling, ported from `Theme` in `flux/install/tui.py`.

use ratatui::style::{Color, Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub const CYAN: Rgb = Rgb(34, 211, 238);
pub const VIOLET: Rgb = Rgb(139, 92, 246);
pub const MUTED: Rgb = Rgb(148, 163, 184);
pub const SUCCESS: Rgb = Rgb(52, 211, 153);
pub const WARN: Rgb = Rgb(251, 191, 36);
pub const DANGER: Rgb = Rgb(248, 113, 113);
pub const RULE: Rgb = Rgb(51, 65, 85);
pub const DIM: Rgb = Rgb(100, 116, 139);
pub const DARK_FG: Rgb = Rgb(15, 23, 42);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    True,
    Ansi256,
    Ansi16,
    Mono,
}

/// Same rules as `Theme.__init__`; `get` reads an environment variable.
pub fn detect_depth(get: &dyn Fn(&str) -> Option<String>) -> Depth {
    let var = |k: &str| get(k).unwrap_or_default().to_lowercase();
    let term = var("TERM");
    let colorterm = var("COLORTERM");
    let term_program = var("TERM_PROGRAM");
    if !var("NO_COLOR").is_empty() || term == "dumb" {
        Depth::Mono
    } else if matches!(colorterm.as_str(), "truecolor" | "24bit")
        || ["kitty", "foot", "alacritty", "ghostty", "wezterm", "direct"].iter().any(|k| term.contains(k))
        || matches!(term_program.as_str(), "wezterm" | "ghostty" | "iterm.app" | "vscode" | "hyper")
    {
        Depth::True
    } else if term.contains("256color") {
        Depth::Ansi256
    } else {
        Depth::Ansi16
    }
}

/// `basic_fg` from tui.py, with the colour each SGR code stands for.
const BASIC_FG: [(Rgb, Color); 10] = [
    (CYAN, Color::LightCyan),
    (Rgb(59, 142, 234), Color::LightBlue),
    (VIOLET, Color::LightMagenta),
    (SUCCESS, Color::LightGreen),
    (WARN, Color::LightYellow),
    (DANGER, Color::LightRed),
    (MUTED, Color::Gray),
    (DIM, Color::DarkGray),
    (RULE, Color::DarkGray),
    (DARK_FG, Color::Black),
];

fn rgb_to_256(Rgb(r, g, b): Rgb) -> u8 {
    if r == g && g == b {
        return match r {
            0..8 => 16,
            249..=255 => 231,
            _ => (((r as f32 - 8.0) / 247.0) * 24.0).round() as u8 + 232,
        };
    }
    let q = |v: u8| (v as f32 / 255.0 * 5.0).round() as u8;
    16 + 36 * q(r) + 6 * q(g) + q(b)
}

fn nearest_basic(Rgb(r, g, b): Rgb) -> Color {
    let dist = |c: Rgb| {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        d(c.0, r) + d(c.1, g) + d(c.2, b)
    };
    BASIC_FG.iter().min_by_key(|(c, _)| dist(*c)).map(|(_, color)| *color).unwrap_or(Color::Gray)
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub depth: Depth,
}

impl Theme {
    pub fn new(depth: Depth) -> Self {
        Self { depth }
    }

    pub fn from_env() -> Self {
        Self::new(detect_depth(&|k| std::env::var(k).ok()))
    }

    /// `Color::Reset` in `Mono`.
    pub fn color(&self, rgb: Rgb) -> Color {
        match self.depth {
            Depth::True => Color::Rgb(rgb.0, rgb.1, rgb.2),
            Depth::Ansi256 => Color::Indexed(rgb_to_256(rgb)),
            Depth::Ansi16 => nearest_basic(rgb),
            Depth::Mono => Color::Reset,
        }
    }

    pub fn fg(&self, rgb: Rgb) -> Style {
        match self.depth {
            Depth::Mono => Style::default(),
            _ => Style::default().fg(self.color(rgb)),
        }
    }

    pub fn bold(&self, rgb: Rgb) -> Style {
        self.fg(rgb).add_modifier(Modifier::BOLD)
    }

    /// Dark text on a coloured background (selected chips); reverse video in `Mono`.
    pub fn on(&self, bg: Rgb) -> Style {
        match self.depth {
            Depth::Mono => Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            _ => Style::default().fg(self.color(DARK_FG)).bg(self.color(bg)).add_modifier(Modifier::BOLD),
        }
    }

    /// Cyan at 0, violet at 1, linear in between.
    pub fn gradient(&self, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        match self.depth {
            Depth::Ansi16 => {
                if t < 0.5 {
                    self.color(CYAN)
                } else {
                    self.color(VIOLET)
                }
            }
            _ => self.color(Rgb(mix(CYAN.0, VIOLET.0), mix(CYAN.1, VIOLET.1), mix(CYAN.2, VIOLET.2))),
        }
    }

    pub fn gradient_style(&self, t: f32) -> Style {
        match self.depth {
            Depth::Mono => Style::default().add_modifier(Modifier::BOLD),
            _ => Style::default().fg(self.gradient(t)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn depth(pairs: &[(&str, &str)]) -> Depth {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        detect_depth(&|k| env.get(k).cloned())
    }

    #[test]
    fn depth_rules_follow_tui_py() {
        assert_eq!(depth(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")]), Depth::Mono);
        assert_eq!(depth(&[("TERM", "dumb")]), Depth::Mono);
        assert_eq!(depth(&[("TERM", "foot")]), Depth::True);
        assert_eq!(depth(&[("COLORTERM", "24bit"), ("TERM", "xterm")]), Depth::True);
        assert_eq!(depth(&[("TERM", "xterm"), ("TERM_PROGRAM", "WezTerm")]), Depth::True);
        assert_eq!(depth(&[("TERM", "xterm-256color")]), Depth::Ansi256);
        assert_eq!(depth(&[("TERM", "linux")]), Depth::Ansi16);
        assert_eq!(depth(&[]), Depth::Ansi16);
    }

    #[test]
    fn gradient_runs_cyan_to_violet() {
        let t = Theme::new(Depth::True);
        assert_eq!(t.gradient(0.0), Color::Rgb(34, 211, 238));
        assert_eq!(t.gradient(1.0), Color::Rgb(139, 92, 246));
        assert_eq!(t.gradient(2.0), Color::Rgb(139, 92, 246));
    }

    #[test]
    fn lower_depths_degrade() {
        assert_eq!(Theme::new(Depth::Ansi16).gradient(0.0), Color::LightCyan);
        assert_eq!(Theme::new(Depth::Ansi16).gradient(1.0), Color::LightMagenta);
        assert_eq!(Theme::new(Depth::Ansi16).fg(SUCCESS).fg, Some(Color::LightGreen));
        assert_eq!(Theme::new(Depth::Ansi16).fg(MUTED).fg, Some(Color::Gray));
        assert_eq!(Theme::new(Depth::Ansi16).fg(RULE).fg, Some(Color::DarkGray));
        assert_eq!(Theme::new(Depth::Ansi256).fg(CYAN).fg, Some(Color::Indexed(81)));
        assert_eq!(Theme::new(Depth::Mono).fg(CYAN).fg, None);
        assert_eq!(Theme::new(Depth::Mono).gradient(0.5), Color::Reset);
    }
}
