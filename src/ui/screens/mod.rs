//! One module per screen; each has a `handle` (keys) and a `draw` (render into the buffer).

pub mod apps;
pub mod compositor;
pub mod confirm;
pub mod disk;
pub mod disk_space;
pub mod distro;
pub mod done;
pub mod install;
pub mod leave;
pub mod locale;
pub mod network;
pub mod storage;
pub mod summary;
pub mod timezone;
pub mod user;
pub mod welcome;

use super::theme::{CYAN, DIM, SUCCESS, Theme};
use super::widgets::{ListItem, RadioList, fit};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

/// Draw `text` at `(x, y)` cut to `max` columns and to `area`; returns the columns used.
pub fn text(buf: &mut Buffer, area: Rect, x: u16, y: u16, max: usize, text: &str, style: Style) -> u16 {
    if y < area.y || y >= area.y + area.height || x < area.x || x >= area.x + area.width {
        return 0;
    }
    let room = ((area.x + area.width - x) as usize).min(max);
    let text = fit(text, room);
    buf.set_stringn(x, y, &text, room, style);
    text.width() as u16
}

/// Indices of the `items` whose text contains `query`, case-insensitively (all of them for an empty query).
pub fn filter_indices<T>(items: &[T], query: &str, haystack: impl Fn(&T) -> String) -> Vec<usize> {
    let q = query.to_lowercase();
    items.iter().enumerate().filter(|(_, it)| haystack(it).to_lowercase().contains(&q)).map(|(i, _)| i).collect()
}

/// Edit a filter query with a typed key; true when the key changed it.
pub fn edit_query(query: &mut String, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            query.push(c);
            true
        }
        KeyCode::Backspace => query.pop().is_some(),
        _ => false,
    }
}

/// Move a list cursor by one with Up/Down, staying inside `len` rows; true when the key was a move.
pub fn move_cursor(cursor: &mut usize, len: usize, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Up => *cursor = cursor.saturating_sub(1),
        KeyCode::Down => *cursor = (*cursor + 1).min(len.saturating_sub(1)),
        _ => return false,
    }
    true
}

/// One option of a single-choice list, with its `▌` only when it has the cursor.
pub fn radio_row(buf: &mut Buffer, row: Rect, theme: &Theme, label: &str, cursor: bool, selected: bool) {
    RadioList { items: vec![ListItem::new(label)], cursor: 0, selected: selected.then_some(0) }.render(row, buf, theme);
    if !cursor {
        // The list draws its cursor on its only row.
        buf[(row.x, row.y)].set_char(' ');
    }
}

/// Options side by side (`◉ one   ○ two`) on row `y`; `▌` in the margin when the row has focus.
pub fn toggle_row(
    buf: &mut Buffer,
    area: Rect,
    y: u16,
    theme: &Theme,
    options: &[&str],
    selected: usize,
    focused: bool,
) {
    if focused && y < area.y + area.height {
        buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
    }
    let mut x = area.x + 2;
    for (i, label) in options.iter().enumerate() {
        let on = i == selected;
        let (mark, mark_style, label_style) = match (on, focused) {
            (true, true) => ("◉", theme.bold(CYAN), theme.bold(CYAN)),
            (true, false) => ("◉", theme.fg(SUCCESS), Style::default()),
            (false, _) => ("○", theme.fg(DIM), theme.fg(DIM)),
        };
        text(buf, area, x, y, 1, mark, mark_style);
        let room = (area.x + area.width).saturating_sub(x + 2) as usize;
        x += 2 + text(buf, area, x + 2, y, room, label, label_style) + 3;
    }
}

/// Binary units, one decimal: `1.8 TiB`, `931.5 GiB`.
pub fn size_label(bytes: u64) -> String {
    const GIB: f64 = (1u64 << 30) as f64;
    let gib = bytes as f64 / GIB;
    if gib >= 1024.0 { format!("{:.1} TiB", gib / 1024.0) } else { format!("{gib:.1} GiB") }
}

/// A file system as `lsblk` names it, in words a person knows.
pub fn fs_name(fstype: &str) -> String {
    match fstype {
        "ntfs" => "NTFS".into(),
        "vfat" => "FAT32".into(),
        "ext4" => "ext4".into(),
        "btrfs" => "Btrfs".into(),
        "crypto_LUKS" => "LUKS".into(),
        "swap" => "swap".into(),
        other => other.to_uppercase(),
    }
}

/// Break `text` at spaces into lines of at most `width` columns (a single longer word stays whole).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}
