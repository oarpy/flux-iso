//! Step 4, second half: `/home` on another disk, and the size of `/`.

use super::disk::{contents_line, title};
use super::{radio_row, size_label, text, toggle_row};
use crate::i18n::Strings;
use crate::plan::StepId;
use crate::plan::validate::{MIN_ROOT_GIB, Problem};
use crate::probe::disks::{Availability, Disk};
use crate::ui::app::App;
use crate::ui::theme::{DANGER, DIM, MUTED, Theme, VIOLET};
use crate::ui::widgets::TextInput;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    pub cursor: usize,
    /// "Choose the size of /" instead of "Use all the space".
    pub custom: bool,
    /// GiB as typed.
    pub input: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// 0 = keep everything on the system disk, `n` = `/home` on `candidates[n - 1]`.
    Home(usize),
    Size,
    SizeInput,
}

/// Other disks that can take `/home`: free ones only (a busy disk is never offered).
pub fn candidates(app: &App) -> Vec<&Disk> {
    app.inv
        .disks
        .iter()
        .filter(|d| matches!(d.availability, Availability::Available) && Some(&d.id) != app.draft.system_disk.as_ref())
        .collect()
}

fn system_disk(app: &App) -> Option<&Disk> {
    app.inv.disks.iter().find(|d| Some(&d.id) == app.draft.system_disk.as_ref())
}

fn stops(app: &App) -> Vec<Stop> {
    let mut out = Vec::new();
    if !candidates(app).is_empty() {
        out.extend((0..=candidates(app).len()).map(Stop::Home));
    }
    out.push(Stop::Size);
    if app.disk_space.custom {
        out.push(Stop::SizeInput);
    }
    out
}

/// The home option the draft currently stands for.
fn home_index(app: &App) -> usize {
    app.draft.home_disk.as_ref().and_then(|id| candidates(app).iter().position(|d| &d.id == id)).map_or(0, |i| i + 1)
}

/// The size field takes typed or pasted digits.
pub fn typing(app: &App) -> bool {
    let stops = stops(app);
    app.disk_space.custom && !matches!(stops[app.disk_space.cursor.min(stops.len() - 1)], Stop::Home(_))
}

pub fn enter(app: &mut App) {
    if home_index(app) == 0 {
        app.draft.home_disk = None;
    }
    let custom = app.draft.root_size_gib.is_some();
    let input = app.draft.root_size_gib.map(|n| n.to_string()).unwrap_or_default();
    app.disk_space = State { cursor: 0, custom, input };
    app.disk_space.cursor = if candidates(app).is_empty() { 0 } else { home_index(app) };
}

/// The typed size, or what is wrong with it (`None` while nothing is typed).
fn root_size(app: &App) -> Result<u64, Option<Problem>> {
    let Ok(n) = app.disk_space.input.parse::<u64>() else { return Err(None) };
    let max = system_disk(app).map_or(u64::MAX, |d| (d.size_bytes >> 30).saturating_sub(2));
    if n < MIN_ROOT_GIB {
        Err(Some(Problem::RootTooSmall))
    } else if n > max {
        Err(Some(Problem::RootTooLarge))
    } else {
        Ok(n)
    }
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let stops = stops(app);
    let here = stops[app.disk_space.cursor.min(stops.len() - 1)];
    match key.code {
        KeyCode::Up | KeyCode::Down => {
            if super::move_cursor(&mut app.disk_space.cursor, stops.len(), key)
                && let Stop::Home(i) = stops[app.disk_space.cursor]
            {
                app.draft.home_disk = i.checked_sub(1).map(|n| candidates(app)[n].id.clone());
            }
        }
        KeyCode::Left | KeyCode::Right if !matches!(here, Stop::Home(_)) => {
            app.disk_space.custom = key.code == KeyCode::Right;
            // The size input row disappears with "all the space"; keep the cursor on the toggle.
            app.disk_space.cursor = app.disk_space.cursor.min(self::stops(app).len() - 1);
        }
        KeyCode::Char(c) if c.is_ascii_digit() && app.disk_space.custom && !matches!(here, Stop::Home(_)) => {
            if app.disk_space.input.len() < 6 {
                app.disk_space.input.push(c);
            }
        }
        KeyCode::Backspace if app.disk_space.custom && !matches!(here, Stop::Home(_)) => {
            app.disk_space.input.pop();
        }
        KeyCode::Enter => {
            if app.disk_space.custom {
                match root_size(app) {
                    Ok(n) => app.draft.root_size_gib = Some(n),
                    Err(_) => return true,
                }
            } else {
                app.draft.root_size_gib = None;
            }
            app.next(StepId::Disk);
        }
        KeyCode::Esc => app.go(StepId::Disk),
        _ => {}
    }
    true
}

fn section(buf: &mut Buffer, area: Rect, y: u16, label: &str, theme: &Theme) {
    text(buf, area, area.x + 1, y, area.width as usize - 1, &label.to_uppercase(), theme.bold(VIOLET));
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    let Some(sys) = system_disk(app) else { return };
    let cands = candidates(app);
    let cursor = app.disk_space.cursor;
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let (heading, sub) = if cands.is_empty() {
        (s.space_title.to_string(), s.space_sub.to_string())
    } else {
        (s.space_home_title.to_string(), s.space_home_sub.to_string())
    };
    text(buf, area, area.x, area.y, w, &heading, bold);
    text(buf, area, area.x, area.y + 1, w, &sub, theme.fg(MUTED));
    let mut y = area.y + 3;
    if !cands.is_empty() {
        let chosen = home_index(app);
        let row = |y| Rect::new(area.x, y, area.width, 1);
        radio_row(buf, row(y), theme, &Strings::with_n(s.home_no, title(sys)), cursor == 0, chosen == 0);
        text(buf, area, area.x + 5, y + 1, w - 5, s.home_no_hint, theme.fg(DIM));
        y += 3;
        for (i, d) in cands.iter().enumerate() {
            let label = Strings::with_n(s.home_yes, title(d));
            radio_row(buf, row(y), theme, &label, cursor == i + 1, chosen == i + 1);
            text(buf, area, area.x + 5, y + 1, w - 5, s.home_yes_hint, theme.fg(DIM));
            let info = format!("{} · {}", size_label(d.size_bytes), contents_line(d, s));
            text(buf, area, area.x + 5, y + 2, w - 5, &info, theme.fg(DIM));
            y += 4;
        }
    }
    section(buf, area, y, s.sizes_section, theme);
    y += 1;
    let size_row_has_focus = matches!(stops(app).get(cursor), Some(Stop::Size));
    toggle_row(
        buf,
        area,
        y,
        theme,
        &[s.size_all, s.size_custom],
        usize::from(app.disk_space.custom),
        size_row_has_focus,
    );
    y += 1;
    let mut root_bytes = sys.size_bytes.saturating_sub(1 << 30);
    if app.disk_space.custom {
        let input_focus = matches!(stops(app).get(cursor), Some(Stop::SizeInput));
        let input = TextInput {
            label: s.size_label,
            value: &app.disk_space.input,
            masked: false,
            focused: input_focus,
            label_width: 12,
        };
        input.render(Rect::new(area.x, y, 34.min(area.width), 1), buf, theme);
        text(buf, area, area.x + 37, y, w.saturating_sub(37), "GiB", theme.fg(DIM));
        if input_focus {
            buf[(area.x, y)].set_char('▌').set_style(theme.fg(crate::ui::theme::CYAN));
        }
        y += 1;
        match root_size(app) {
            Ok(n) => root_bytes = n << 30,
            Err(problem) => {
                let msg = match problem {
                    Some(Problem::RootTooSmall) => Strings::with_n(s.root_too_small, MIN_ROOT_GIB),
                    Some(Problem::RootTooLarge) => {
                        Strings::with_n(s.root_too_large, (sys.size_bytes >> 30).saturating_sub(2))
                    }
                    _ => s.size_empty.to_string(),
                };
                let style = if problem.is_some() { theme.fg(DANGER) } else { theme.fg(DIM) };
                text(buf, area, area.x + 3, y, w - 3, &msg, style);
            }
        }
        y += 1;
    }
    let mut parts = vec![format!("/  {}", size_label(root_bytes))];
    if let Some(home) = cands.get(home_index(app).wrapping_sub(1)) {
        parts.push(format!("/home {}", size_label(home.size_bytes)));
    }
    parts.push("EFI 1 GiB".to_string());
    text(buf, area, area.x + 2, y + 1, w - 2, &parts.join("  ·  "), theme.fg(DIM));
}
