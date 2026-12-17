//! Screen 1: logo, hardware summary and the checks box.

use super::text;
use crate::i18n::Strings;
use crate::probe::Inventory;
use crate::probe::disks::Availability;
use crate::probe::gpu::NvidiaStatus;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::logo::{self, LogoSize, MARK};
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, RULE, SUCCESS, Theme, WARN};
use crate::ui::widgets::{fit, key_bar};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Block, BorderType, Borders, Widget};

/// Real runs need UEFI; a simulation can look at everything anyway.
pub fn blocked(app: &App) -> bool {
    app.mode == crate::mode::Mode::Real && !app.inv.uefi
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    match key.code {
        KeyCode::Enter if !blocked(app) && app.inv.online => app.go(crate::plan::StepId::Distro),
        KeyCode::Enter if !blocked(app) => super::network::enter(app),
        KeyCode::Esc | KeyCode::Char('q') => app.screen = Screen::Leave(Box::new(Screen::Welcome)),
        _ => {}
    }
    Outcome::Continue
}

fn available_disks(inv: &Inventory) -> usize {
    inv.disks.iter().filter(|d| d.availability == Availability::Available).count()
}

/// The marketing name in the last `[...]` of an lspci name, or the whole name.
pub fn short_gpu(name: &str) -> &str {
    name.rfind('[').and_then(|i| name[i + 1..].strip_suffix(']').map(str::trim)).unwrap_or(name)
}

fn hardware_line(inv: &Inventory, s: &Strings) -> String {
    let n = inv.disks.len();
    let disks = Strings::with_n(if n == 1 { s.disks_total_one } else { s.disks_total_many }, n);
    let mut parts = vec![fit(&inv.cpu_model, 34)];
    parts.extend(inv.gpus.first().map(|g| fit(short_gpu(g), 30)));
    // The kernel hides some RAM; round up so 32 GiB of modules reads as 32.
    parts.push(format!("{} GiB", inv.mem_bytes.div_ceil(1 << 30)));
    parts.push(disks);
    parts.join(" · ")
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let inv = &app.inv;
    let mark_w = 19u16;
    let word = LogoSize::Large;
    let block_w = mark_w + 3 + word.width();
    let x0 = area.x + area.width.saturating_sub(block_w) / 2;
    let y0 = area.y + 1;
    logo::render(Rect::new(x0, y0, mark_w, MARK.len() as u16), buf, theme, LogoSize::Mark);
    let wx = x0 + mark_w + 3;
    logo::render(Rect::new(wx, y0 + 1, word.width(), word.height()), buf, theme, word);
    let sub = area.width as usize;
    text(buf, area, wx, y0 + 7, sub, s.welcome_title, theme.bold(MUTED));
    let version = format!("{}  v{}", s.live_iso, env!("CARGO_PKG_VERSION"));
    text(buf, area, wx, y0 + 8, sub, &version, theme.fg(DIM));

    let hw = hardware_line(inv, s);
    let hw_w = unicode_width::UnicodeWidthStr::width(hw.as_str()).min(area.width as usize - 2);
    text(buf, area, area.x + (area.width - hw_w as u16) / 2, y0 + 10, hw_w, &hw, theme.fg(MUTED));

    let bw = 72.min(area.width.saturating_sub(4));
    let bx = area.x + (area.width - bw) / 2;
    let boxr = Rect::new(bx, y0 + 12, bw, 5);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.fg(RULE))
        .title_top(ratatui::text::Span::styled(format!(" {} ", s.before_title), theme.bold(MUTED)));
    let block = if matches!(app.mode, crate::mode::Mode::Simulation(_)) {
        block.title_top(ratatui::text::Line::styled(format!(" {} ", s.sim_badge), theme.fg(WARN)).right_aligned())
    } else {
        block
    };
    let inner = block.inner(boxr);
    block.render(boxr, buf);

    let n = available_disks(inv);
    let disks_label = Strings::with_n(if n == 1 { s.check_disks_one } else { s.check_disks_many }, n);
    let rows: [(bool, &str, Option<&str>); 3] = [
        (inv.uefi, s.check_uefi, None),
        (inv.online, if inv.online { s.check_online } else { s.check_offline }, None),
        (n > 0, &disks_label, Some(s.check_usb_note)),
    ];
    for (i, (ok, label, note)) in rows.iter().enumerate() {
        let y = inner.y + i as u16;
        let (mark, style): (&str, Style) = if *ok { ("✓", theme.fg(SUCCESS)) } else { ("✗", theme.fg(DANGER)) };
        text(buf, inner, inner.x + 1, y, 1, mark, style);
        let used = text(buf, inner, inner.x + 4, y, inner.width as usize - 5, label, Style::default());
        if let Some(note) = note {
            text(buf, inner, inner.x + 4 + used + 2, y, inner.width as usize - 8 - used as usize, note, theme.fg(DIM));
        }
    }
    let warning = match &inv.nvidia {
        NvidiaStatus::PreTuring(name) => Some(Strings::with_n(s.warn_pre_turing, name)),
        NvidiaStatus::Unknown(_) => Some(s.warn_gpu_unknown.to_string()),
        _ => None,
    };
    let mut my = boxr.y + boxr.height + 1;
    if let Some(w) = warning {
        let lines = super::wrap(&w, bw as usize);
        for (i, line) in lines.iter().enumerate() {
            text(buf, area, bx, boxr.y + boxr.height + i as u16, bw as usize, line, theme.fg(WARN));
        }
        my += lines.len() as u16;
    }
    if blocked(app) {
        text(buf, area, bx + 1, my, bw as usize, s.bios_unsupported, theme.bold(DANGER));
    } else {
        text(buf, area, bx + 1, my, bw as usize, &format!("▶ {}", s.menu_start), theme.bold(CYAN));
    }
    let keys: Vec<(&str, &str)> =
        if blocked(app) { vec![("q", s.key_quit)] } else { vec![("Enter", s.menu_start), ("q", s.key_quit)] };
    let bar = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
    key_bar(bar, buf, theme, &keys, app.sim_badge());
}
