#![allow(dead_code)]

use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

/// Draw one frame on a `w`×`h` test terminal and return it as text, trailing spaces trimmed per line.
pub fn render_to_string(draw: impl FnOnce(&mut Frame), w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(draw).unwrap();
    let buf = terminal.backend().buffer();
    let mut out = Vec::new();
    for y in 0..h {
        let mut line = String::new();
        let mut x = 0;
        while x < w {
            let symbol = buf[(x, y)].symbol();
            line.push_str(symbol);
            // A wide glyph owns the next cell(s) too; skip them.
            x += (unicode_width::UnicodeWidthStr::width(symbol) as u16).max(1);
        }
        out.push(line.trim_end().to_string());
    }
    out.join("\n")
}
