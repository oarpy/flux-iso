//! "Quit the installer?" over whatever screen asked.

use super::text;
use crate::i18n::Strings;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::theme::{CYAN, MUTED, RULE, Theme, WARN};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    let Screen::Leave(inner) = &app.screen else { return Outcome::Continue };
    match key.code {
        KeyCode::Char('y' | 'Y' | 's' | 'S') => return Outcome::Quit,
        KeyCode::Char('n' | 'N') | KeyCode::Esc | KeyCode::Enter => app.screen = (**inner).clone(),
        _ => {}
    }
    Outcome::Continue
}

pub fn draw(area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = 46.min(area.width);
    let h = 6.min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    Clear.render(r, buf);
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(theme.fg(RULE));
    let inner = block.inner(r);
    block.render(r, buf);
    let x = inner.x + 2;
    text(buf, inner, x, inner.y + 1, inner.width as usize - 4, s.leave_title, theme.bold(WARN));
    text(buf, inner, x, inner.y + 2, inner.width as usize - 4, s.leave_body, theme.fg(MUTED));
    let used = text(buf, inner, x, inner.y + 3, 3, "y", theme.bold(CYAN)) + 1;
    let used = used + text(buf, inner, x + used, inner.y + 3, 12, s.key_quit, theme.fg(MUTED)) + 3;
    let used = used + text(buf, inner, x + used, inner.y + 3, 3, "n", theme.bold(CYAN)) + 1;
    text(buf, inner, x + used, inner.y + 3, 14, s.key_stay, theme.fg(MUTED));
}
