//! One module per screen; each has a `handle` (keys) and a `draw` (render into the buffer).

pub mod distro;
pub mod leave;
pub mod locale;
pub mod timezone;
pub mod welcome;

use super::widgets::fit;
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
