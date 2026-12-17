//! The last stop before erasing: the disks that go, and the word that has to be typed.

use super::disk::{contents_line, title};
use super::{size_label, text};
use crate::i18n::Strings;
use crate::plan::DiskId;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::screens::summary;
use crate::ui::theme::{CYAN, MUTED, RULE, SUCCESS, Theme, WARN};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};

#[derive(Debug, Default)]
pub struct State {
    pub typed: String,
}

/// The disks that will be wiped: the system disk, then `/home`'s.
fn wiped(app: &App) -> Vec<&DiskId> {
    app.draft.system_disk.iter().chain(app.draft.home_disk.iter()).collect()
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    let s = app.strings();
    match key.code {
        KeyCode::Esc => app.screen = Screen::Step(crate::plan::StepId::Summary),
        KeyCode::Backspace => {
            app.confirm.typed.pop();
        }
        KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            app.confirm.typed.push(c);
        }
        KeyCode::Enter => {
            if app.confirm.typed != s.confirm_word {
                app.toast = Some(Strings::with_n(s.toast_confirm_word, s.confirm_word));
            } else if !summary::ready(app) {
                // Something changed under us (it cannot today, but never erase on a stale check).
                app.screen = Screen::Step(crate::plan::StepId::Summary);
            } else if let Some(plan) = app.draft.to_plan() {
                return Outcome::Install(plan, app.secrets.clone());
            }
        }
        _ => {}
    }
    Outcome::Continue
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let ids = wiped(app);
    let h = (ids.len() as u16 + 8).min(area.height);
    let w = 70.min(area.width.saturating_sub(4));
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height.saturating_sub(h)) / 2, w, h);
    Clear.render(r, buf);
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(theme.fg(RULE));
    let inner = block.inner(r);
    block.render(r, buf);
    text(buf, r, r.x + 2, r.y, r.width as usize - 4, &format!(" {} ", s.confirm_title), theme.bold(WARN));
    let back = format!(" {} ", s.confirm_back);
    let bx = r.x + r.width - 2 - unicode_width::UnicodeWidthStr::width(back.as_str()) as u16;
    text(buf, r, bx, r.y, back.len(), &back, theme.fg(MUTED));

    let x = inner.x + 2;
    let iw = inner.width as usize - 4;
    let mut y = inner.y + 1;
    text(buf, inner, x, y, iw, s.confirm_intro, Style::default());
    for id in ids {
        y += 1;
        let line = match app.inv.disks.iter().find(|d| &d.id == id) {
            Some(d) => format!("• {} · {}  ({})", title(d), size_label(d.size_bytes), contents_line(d, s)),
            None => format!("• {}", id.0),
        };
        text(buf, inner, x + 2, y, iw - 2, &line, theme.fg(MUTED));
    }
    y += 2;
    let word = s.confirm_word;
    let prompt = Strings::with_n(s.confirm_prompt, word);
    text(buf, inner, x, y, iw, &prompt, Style::default());
    // The word in the prompt stands out.
    if let Some(at) = prompt.find(word) {
        let col = unicode_width::UnicodeWidthStr::width(&prompt[..at]) as u16;
        text(buf, inner, x + col, y, word.len(), word, theme.bold(WARN));
    }
    y += 1;
    text(buf, inner, x, y, 1, "›", theme.bold(CYAN));
    let ok = app.confirm.typed == word;
    let style = if ok { theme.bold(SUCCESS) } else { Style::default().add_modifier(Modifier::BOLD) };
    let used = text(buf, inner, x + 2, y, iw.saturating_sub(4), &app.confirm.typed, style);
    text(buf, inner, x + 2 + used, y, 1, "▏", theme.fg(CYAN));
}
