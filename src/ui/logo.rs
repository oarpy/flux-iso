//! The Flux wordmark and mark, painted with the cyan to violet gradient.
//! The wordmarks are `compose_wordmark(WORDMARK_GLYPHS_*)` from `flux/install/tui.py`
//! (a test re-composes them from the glyph tables); `MARK` is the welcome-frame logo.

use super::theme::Theme;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthChar;

pub const WORDMARK_L: [&str; 5] = [
    "███████  ██       ██   ██  ██    ██",
    "██       ██       ██   ██   ▀█▄▄█▀ ",
    "██████   ██       ██   ██     ██   ",
    "██       ██       ██   ██   ▄█▀▀█▄ ",
    "██       ███████  ▀█████▀  ██    ██",
];
pub const WORDMARK_M: [&str; 3] =
    ["██▀▀▀  ██     ██  ██  ▀█▄▄█▀", "██▀▀   ██     ██  ██    ██  ", "██     ██▄▄▄  ▀█▄▄█▀  ▄█▀▀█▄"];
pub const WORDMARK_S: [&str; 2] = ["█▀▀ █   █ █ ▀▄▀", "█▀  █▄▄ █▄█ ▄▀▄"];

/// Half-block mark, 19 columns by 9 rows.
pub const MARK: [&str; 9] = [
    "             ▄███▄ ",
    " ▄████████  ██▀▀██ ",
    "▄██         ██ ███ ",
    "██          ████▀  ",
    "██▄     ▄▄▄███▀    ",
    "██████████▀▀██     ",
    "██          ██     ",
    "██          ██▄ ▄▄▄",
    "██          ▀▀████▀",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoSize {
    Large,
    Medium,
    Small,
    Mark,
}

impl LogoSize {
    pub fn rows(self) -> &'static [&'static str] {
        match self {
            LogoSize::Large => &WORDMARK_L,
            LogoSize::Medium => &WORDMARK_M,
            LogoSize::Small => &WORDMARK_S,
            LogoSize::Mark => &MARK,
        }
    }

    pub fn width(self) -> u16 {
        self.rows()[0].chars().count() as u16
    }

    pub fn height(self) -> u16 {
        self.rows().len() as u16
    }
}

/// Paint the logo at the top-left of `area`, each column in `theme.gradient(x / width)`.
/// Rows or columns that do not fit are cut.
pub fn render(area: Rect, buf: &mut Buffer, theme: &Theme, size: LogoSize) {
    let width = size.width().max(1);
    for (dy, row) in size.rows().iter().enumerate().take(area.height as usize) {
        for (dx, ch) in row.chars().enumerate().take(area.width as usize) {
            if ch == ' ' || ch.width().unwrap_or(0) == 0 {
                continue;
            }
            let t = dx as f32 / (width - 1).max(1) as f32;
            buf[(area.x + dx as u16, area.y + dy as u16)].set_char(ch).set_style(theme.gradient_style(t));
        }
    }
}

// Glyph tables and composer, kept to prove the constants above.
#[cfg(test)]
const GLYPHS_L: [(char, [&str; 10]); 4] = [
    (
        'F',
        ["#######", "#######", "##.....", "##.....", "######.", "######.", "##.....", "##.....", "##.....", "##....."],
    ),
    (
        'L',
        ["##.....", "##.....", "##.....", "##.....", "##.....", "##.....", "##.....", "##.....", "#######", "#######"],
    ),
    (
        'U',
        ["##...##", "##...##", "##...##", "##...##", "##...##", "##...##", "##...##", "##...##", "#######", ".#####."],
    ),
    (
        'X',
        [
            "##....##", "##....##", ".##..##.", "..####..", "...##...", "...##...", "..####..", ".##..##.", "##....##",
            "##....##",
        ],
    ),
];
#[cfg(test)]
const GLYPHS_M: [(char, [&str; 6]); 4] = [
    ('F', ["#####", "##...", "####.", "##...", "##...", "##..."]),
    ('L', ["##...", "##...", "##...", "##...", "##...", "#####"]),
    ('U', ["##..##", "##..##", "##..##", "##..##", "##..##", ".####."]),
    ('X', ["##..##", ".####.", "..##..", "..##..", ".####.", "##..##"]),
];
#[cfg(test)]
const GLYPHS_S: [(char, [&str; 4]); 4] = [
    ('F', ["###", "#..", "##.", "#.."]),
    ('L', ["#..", "#..", "#..", "###"]),
    ('U', ["#.#", "#.#", "#.#", "###"]),
    ('X', ["#.#", ".#.", ".#.", "#.#"]),
];

#[cfg(test)]
fn compose<const H: usize>(glyphs: &[(char, [&str; H]); 4], gap: usize) -> Vec<String> {
    let rows: Vec<String> =
        (0..H).map(|r| glyphs.iter().map(|(_, g)| g[r]).collect::<Vec<_>>().join(&".".repeat(gap))).collect();
    rows.chunks(2)
        .map(|pair| {
            let bottom = pair.get(1).map(String::as_str).unwrap_or("");
            pair[0]
                .chars()
                .zip(bottom.chars().chain(std::iter::repeat('.')))
                .map(|(a, b)| match (a == '#', b == '#') {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    _ => ' ',
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    fn rectangular(rows: &[&str]) {
        let w = rows[0].width();
        assert!(rows.iter().all(|r| r.width() == w), "{rows:?}");
    }

    #[test]
    fn logos_are_rectangular() {
        rectangular(&WORDMARK_L);
        rectangular(&WORDMARK_M);
        rectangular(&WORDMARK_S);
        rectangular(&MARK);
        assert_eq!(WORDMARK_L.len(), 5);
        assert_eq!(WORDMARK_M.len(), 3);
        assert_eq!(WORDMARK_S.len(), 2);
        assert_eq!(MARK.len(), 9);
    }

    #[test]
    fn wordmarks_match_the_glyph_tables() {
        assert_eq!(compose(&GLYPHS_L, 2), &WORDMARK_L[..]);
        assert_eq!(compose(&GLYPHS_M, 2), &WORDMARK_M[..]);
        assert_eq!(compose(&GLYPHS_S, 1), &WORDMARK_S[..]);
    }
}
