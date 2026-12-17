//! Step 1: CachyOS or Arch Linux.

use super::text;
use crate::i18n::Strings;
use crate::plan::{Distro, StepId};
use crate::probe::system::CpuLevel;
use crate::ui::app::App;
use crate::ui::theme::{DIM, MUTED, Theme};
use crate::ui::widgets::{ListItem, RadioList};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// CachyOS first: it is the default.
const ORDER: [Distro; 2] = [Distro::Cachyos, Distro::Arch];

#[derive(Debug, Default)]
pub struct State {
    pub cursor: usize,
}

pub fn enter(app: &mut App) {
    app.distro.cursor = app.draft.distro.and_then(|d| ORDER.iter().position(|x| *x == d)).unwrap_or(0);
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    if super::move_cursor(&mut app.distro.cursor, ORDER.len(), key) {
        return true;
    }
    if key.code == KeyCode::Enter {
        app.draft.distro = Some(ORDER[app.distro.cursor]);
        app.next(StepId::Distro);
        return true;
    }
    false
}

fn cpu_line(level: CpuLevel, s: &Strings) -> String {
    match level {
        CpuLevel::X86_64 => s.cpu_base_line.to_string(),
        CpuLevel::V3 => Strings::with_n(s.cpu_level_line, "x86-64-v3"),
        CpuLevel::V4 => Strings::with_n(s.cpu_level_line, "x86-64-v4"),
    }
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.distro_title, Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.distro_sub, theme.fg(MUTED));
    for (i, d) in ORDER.iter().enumerate() {
        let y = area.y + 3 + i as u16 * 4;
        let row = Rect::new(area.x, y, area.width, 1);
        let on = i == app.distro.cursor;
        RadioList { items: vec![ListItem::new(d.label())], cursor: 0, selected: on.then_some(0) }
            .render(row, buf, theme);
        if !on {
            // The list draws its cursor on its only row; only the current choice keeps it.
            buf[(row.x, y)].set_char(' ');
        }
        let (desc, extra) = match d {
            Distro::Cachyos => (s.distro_cachyos_desc.to_string(), Some(cpu_line(app.inv.cpu_level, s))),
            Distro::Arch => (s.distro_arch_desc.to_string(), None),
        };
        text(buf, area, area.x + 5, y + 1, w - 5, &desc, theme.fg(DIM));
        if let Some(extra) = extra {
            text(buf, area, area.x + 5, y + 2, w - 5, &extra, theme.fg(DIM));
        }
    }
}
