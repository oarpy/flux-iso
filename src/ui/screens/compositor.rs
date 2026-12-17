//! Step 7: which compositor Flux is installed for.

use super::{move_cursor, radio_row, text};
use crate::i18n::Strings;
use crate::plan::{Compositor, StepId};
use crate::ui::app::App;
use crate::ui::theme::{DIM, MUTED, Theme};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    pub cursor: usize,
}

/// These two come from the AUR and are installed by Flux's first-boot installer.
fn from_aur(c: Compositor) -> bool {
    matches!(c, Compositor::Mango | Compositor::Umbriel)
}

fn index_of(c: Compositor) -> usize {
    Compositor::ALL.iter().position(|x| *x == c).unwrap_or(0)
}

/// Hyprland is chosen until the user picks another.
pub fn enter(app: &mut App) {
    let current = *app.draft.compositor.get_or_insert(Compositor::Hyprland);
    app.compositor.cursor = index_of(current);
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Up | KeyCode::Down => {
            move_cursor(&mut app.compositor.cursor, Compositor::ALL.len(), key);
            app.draft.compositor = Some(Compositor::ALL[app.compositor.cursor]);
        }
        KeyCode::Enter => {
            app.draft.compositor = Some(Compositor::ALL[app.compositor.cursor]);
            app.next(StepId::Compositor);
        }
        _ => return false,
    }
    true
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.comp_title, Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.comp_sub, theme.fg(MUTED));

    // A blank row between options when the screen is tall enough, none on the 80x24 console.
    let lines: u16 = Compositor::ALL.iter().map(|c| 2 + u16::from(from_aur(*c))).sum();
    let gap = u16::from(area.height >= 3 + lines + Compositor::ALL.len() as u16 - 1);
    let mut y = area.y + 3;
    for (i, comp) in Compositor::ALL.iter().enumerate() {
        let focused = app.compositor.cursor == i;
        radio_row(
            buf,
            Rect::new(area.x, y, area.width, 1),
            theme,
            comp.label(),
            focused,
            app.draft.compositor == Some(*comp),
        );
        text(buf, area, area.x + 5, y + 1, w - 5, s.comp_desc[i], theme.fg(MUTED));
        y += 2;
        if from_aur(*comp) {
            text(buf, area, area.x + 5, y, w - 5, s.comp_first_boot, theme.fg(DIM));
            y += 1;
        }
        y += gap;
    }
}
