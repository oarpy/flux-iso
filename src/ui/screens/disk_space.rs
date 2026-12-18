//! Step 4, second half: `/home` on another disk, the size of `/` and, with a `/home` disk, the size of `/home`.

use super::disk::{contents_line, title};
use super::{radio_row, size_label, text, toggle_row};
use crate::i18n::Strings;
use crate::plan::validate::{MIN_HOME_GIB, MIN_ROOT_GIB, Problem, disk_gib, max_home_gib, max_root_gib};
use crate::plan::{DiskId, StepId};
use crate::probe::disks::{Availability, Disk};
use crate::ui::app::App;
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, Theme, VIOLET};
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
    /// GiB of `/` as typed.
    pub input: String,
    /// "Choose the size of /home" instead of "Use all the space" (only with a `/home` disk).
    pub home_custom: bool,
    /// GiB of `/home` as typed.
    pub home_input: String,
    /// The `/home` disk as it was when the screen was entered; Esc puts it back.
    pub entry_home: Option<DiskId>,
}

/// Which partition a size row is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Root,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// 0 = keep everything on the system disk, `n` = `/home` on `candidates[n - 1]`.
    Home(usize),
    /// The "all the space / choose the size" toggle of a partition.
    Size(Part),
    /// The typed size of a partition.
    SizeInput(Part),
}

impl Stop {
    fn part(self) -> Option<Part> {
        match self {
            Stop::Home(_) => None,
            Stop::Size(p) | Stop::SizeInput(p) => Some(p),
        }
    }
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

/// The chosen `/home` disk, when it is one of the candidates.
fn home_disk(app: &App) -> Option<&Disk> {
    candidates(app).get(home_index(app).wrapping_sub(1)).copied()
}

fn custom(app: &App, part: Part) -> bool {
    match part {
        Part::Root => app.disk_space.custom,
        Part::Home => app.disk_space.home_custom,
    }
}

fn input(app: &App, part: Part) -> &str {
    match part {
        Part::Root => &app.disk_space.input,
        Part::Home => &app.disk_space.home_input,
    }
}

fn input_mut(app: &mut App, part: Part) -> &mut String {
    match part {
        Part::Root => &mut app.disk_space.input,
        Part::Home => &mut app.disk_space.home_input,
    }
}

fn stops(app: &App) -> Vec<Stop> {
    let mut out = Vec::new();
    if !candidates(app).is_empty() {
        out.extend((0..=candidates(app).len()).map(Stop::Home));
    }
    let mut parts = vec![Part::Root];
    if home_disk(app).is_some() {
        parts.push(Part::Home);
    }
    for part in parts {
        out.push(Stop::Size(part));
        if custom(app, part) {
            out.push(Stop::SizeInput(part));
        }
    }
    out
}

fn focused(app: &App) -> Stop {
    let stops = stops(app);
    stops[app.disk_space.cursor.min(stops.len() - 1)]
}

/// The home option the draft currently stands for.
fn home_index(app: &App) -> usize {
    app.draft.home_disk.as_ref().and_then(|id| candidates(app).iter().position(|d| &d.id == id)).map_or(0, |i| i + 1)
}

/// The size field takes typed or pasted digits.
pub fn typing(app: &App) -> bool {
    focused(app).part().is_some_and(|p| custom(app, p))
}

pub fn enter(app: &mut App) {
    if home_index(app) == 0 {
        app.draft.home_disk = None;
    }
    let d = &app.draft;
    app.disk_space = State {
        cursor: 0,
        custom: d.root_size_gib.is_some(),
        input: d.root_size_gib.map(|n| n.to_string()).unwrap_or_default(),
        home_custom: d.home_size_gib.is_some(),
        home_input: d.home_size_gib.map(|n| n.to_string()).unwrap_or_default(),
        entry_home: d.home_disk.clone(),
    };
    app.disk_space.cursor = if candidates(app).is_empty() { 0 } else { home_index(app) };
}

/// The largest size `part` can have, from its disk.
fn max_size(app: &App, part: Part) -> u64 {
    match part {
        Part::Root => system_disk(app).map_or(u64::MAX, |d| max_root_gib(disk_gib(d))),
        Part::Home => home_disk(app).map_or(u64::MAX, |d| max_home_gib(disk_gib(d))),
    }
}

/// The typed size of `part`, or what is wrong with it (`None` while nothing is typed).
fn typed_size(app: &App, part: Part) -> Result<u64, Option<Problem>> {
    let Ok(n) = input(app, part).parse::<u64>() else { return Err(None) };
    let (min, small, large) = match part {
        Part::Root => (MIN_ROOT_GIB, Problem::RootTooSmall, Problem::RootTooLarge),
        Part::Home => (MIN_HOME_GIB, Problem::HomeTooSmall, Problem::HomeTooLarge),
    };
    if n < min {
        Err(Some(small))
    } else if n > max_size(app, part) {
        Err(Some(large))
    } else {
        Ok(n)
    }
}

/// The size to store for `part`: `None` for all the space, or the typed size (`Err` when it is not valid).
fn chosen_size(app: &App, part: Part) -> Result<Option<u64>, ()> {
    if custom(app, part) { typed_size(app, part).map(Some).map_err(|_| ()) } else { Ok(None) }
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let here = focused(app);
    match key.code {
        // Moving only moves the focus: choosing a /home disk (a disk to erase) is Space or Left/Right; Enter only advances.
        KeyCode::Up | KeyCode::Down => {
            let len = stops(app).len();
            super::move_cursor(&mut app.disk_space.cursor, len, key);
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if let Stop::Home(i) = here => {
            app.draft.home_disk = i.checked_sub(1).map(|n| candidates(app)[n].id.clone());
        }
        KeyCode::Left | KeyCode::Right if let Some(part) = here.part() => {
            let on = key.code == KeyCode::Right;
            match part {
                Part::Root => app.disk_space.custom = on,
                Part::Home => app.disk_space.home_custom = on,
            }
            // The size input row disappears with "all the space"; keep the cursor on the toggle.
            if let Some(at) = stops(app).iter().position(|s| *s == Stop::Size(part)) {
                app.disk_space.cursor = at;
            }
        }
        KeyCode::Char(c) if c.is_ascii_digit() && typing(app) => {
            let part = here.part().expect("typing is on a size row");
            let field = input_mut(app, part);
            if field.len() < 6 {
                field.push(c);
            }
        }
        KeyCode::Backspace if typing(app) => {
            let part = here.part().expect("typing is on a size row");
            input_mut(app, part).pop();
        }
        KeyCode::Enter => {
            let Ok(root) = chosen_size(app, Part::Root) else { return true };
            let home = if home_disk(app).is_some() {
                let Ok(home) = chosen_size(app, Part::Home) else { return true };
                home
            } else {
                None
            };
            app.draft.root_size_gib = root;
            app.draft.home_size_gib = home;
            app.next(StepId::Disk);
        }
        KeyCode::Esc => {
            app.draft.home_disk = app.disk_space.entry_home.clone();
            app.go(StepId::Disk);
        }
        _ => {}
    }
    true
}

fn section(buf: &mut Buffer, area: Rect, y: u16, label: &str, theme: &Theme) {
    text(buf, area, area.x + 1, y, area.width as usize - 1, &label.to_uppercase(), theme.bold(VIOLET));
}

/// Heading rows that stay put while the rest scrolls.
const FIXED: u16 = 3;

/// The screen can be taller than the area (several candidate disks): draw it whole off-screen, then show the
/// window that keeps the focused stop in view.
pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let rows = FIXED + 4 * candidates(app).len() as u16 + 22;
    let full = Rect::new(area.x, area.y, area.width, rows.max(area.height));
    let mut scratch = Buffer::empty(full);
    let (start, end) = body(app, full, &mut scratch, theme, s);
    let mut offset = end.saturating_sub(area.height);
    if start < FIXED + offset {
        offset = start.saturating_sub(FIXED);
    }
    for dy in 0..area.height {
        let sy = if dy < FIXED { dy } else { dy + offset };
        for x in area.x..area.x + area.width {
            buf[(x, area.y + dy)] = scratch[(x, area.y + sy)].clone();
        }
    }
}

/// What one size group shows: the size the partition gets (`None` when the typed size is not valid).
struct SizeGroup {
    /// The row (relative to the area) under the group, for scrolling.
    bottom: u16,
    size: Option<u64>,
}

/// The toggle of `part`, and its input with what is wrong with it when the size is typed. `disk_bytes` is the
/// space the partition gets with "all the space".
#[allow(clippy::too_many_arguments)]
fn size_group(
    app: &App,
    area: Rect,
    buf: &mut Buffer,
    y: &mut u16,
    part: Part,
    disk_bytes: u64,
    theme: &Theme,
    s: &Strings,
) -> SizeGroup {
    let w = area.width as usize;
    let (custom_label, input_label) = match part {
        Part::Root => (s.size_custom, s.size_label),
        Part::Home => (s.size_home_custom, s.size_home_label),
    };
    let here = focused(app);
    toggle_row(
        buf,
        area,
        *y,
        theme,
        &[s.size_all, custom_label],
        usize::from(custom(app, part)),
        here == Stop::Size(part),
    );
    *y += 1;
    let mut size = Some(disk_bytes);
    if custom(app, part) {
        let input_focus = here == Stop::SizeInput(part);
        let field = TextInput {
            label: input_label,
            value: input(app, part),
            masked: false,
            focused: input_focus,
            label_width: 15,
        };
        field.render(Rect::new(area.x, *y, 34.min(area.width), 1), buf, theme);
        text(buf, area, area.x + 37, *y, w.saturating_sub(37), "GiB", theme.fg(DIM));
        if input_focus {
            buf[(area.x, *y)].set_char('▌').set_style(theme.fg(CYAN));
        }
        *y += 1;
        match typed_size(app, part) {
            Ok(n) => size = Some(n << 30),
            Err(problem) => {
                size = None;
                let msg = match problem {
                    Some(Problem::RootTooSmall) => Strings::with_n(s.root_too_small, MIN_ROOT_GIB),
                    Some(Problem::HomeTooSmall) => Strings::with_n(s.root_too_small, MIN_HOME_GIB),
                    Some(Problem::RootTooLarge | Problem::HomeTooLarge) => {
                        Strings::with_n(s.root_too_large, max_size(app, part))
                    }
                    _ => s.size_empty.to_string(),
                };
                let style = if problem.is_some() { theme.fg(DANGER) } else { theme.fg(DIM) };
                text(buf, area, area.x + 3, *y, w - 3, &msg, style);
            }
        }
        *y += 1;
    }
    SizeGroup { bottom: *y - area.y, size }
}

/// `parts` joined with " · ", broken between parts only (so "/home 3.6 TiB" never splits), drawn dim from `y`.
fn layout_lines(buf: &mut Buffer, area: Rect, y: &mut u16, parts: Vec<String>, theme: &Theme) {
    let w = area.width as usize;
    let mut lines: Vec<String> = Vec::new();
    for part in parts {
        match lines.last_mut() {
            Some(line) if unicode_width::UnicodeWidthStr::width(line.as_str()) + 3 + part.len() <= w - 2 => {
                line.push_str(" · ");
                line.push_str(&part);
            }
            _ => lines.push(part),
        }
    }
    for line in lines {
        text(buf, area, area.x + 2, *y, w - 2, &line, theme.fg(DIM));
        *y += 1;
    }
}

/// Draws everything; returns the rows (relative to `area`) that the focused stop needs.
fn body(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) -> (u16, u16) {
    let mut focus = (0, 0);
    let w = area.width as usize;
    let Some(sys) = system_disk(app) else { return focus };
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
        if cursor == 0 {
            focus = (y - area.y, y - area.y + 2);
        }
        radio_row(buf, row(y), theme, &Strings::with_n(s.home_no, title(sys)), cursor == 0, chosen == 0);
        text(buf, area, area.x + 5, y + 1, w - 5, s.home_no_hint, theme.fg(DIM));
        y += 3;
        for (i, d) in cands.iter().enumerate() {
            if cursor == i + 1 {
                focus = (y - area.y, y - area.y + 3);
            }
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
    let home = home_disk(app);
    // With two disks each size says which disk it is on.
    let on = |buf: &mut Buffer, y: &mut u16, template: &str, d: &Disk| {
        text(buf, area, area.x + 2, *y, w - 2, &Strings::with_n(template, title(d)), theme.fg(MUTED));
        *y += 1;
    };
    let root_top = y - area.y;
    if home.is_some() {
        on(buf, &mut y, s.size_root_on, sys);
    }
    let sys_rest = sys.size_bytes.saturating_sub(1 << 30);
    let root = size_group(app, area, buf, &mut y, Part::Root, sys_rest, theme, s);
    let mut root_focus = (root_top, root.bottom);
    let mut home_group = None;
    if let Some(hd) = home {
        let top = y - area.y;
        on(buf, &mut y, s.size_home_on, hd);
        let g = size_group(app, area, buf, &mut y, Part::Home, hd.size_bytes, theme, s);
        home_group = Some(((top, g.bottom), g.size));
    }
    // Where the rest of each disk goes: unallocated after a custom size.
    if let Some(root_size) = root.size {
        let mut parts = vec![format!("/ {}", gib_or_size(app.disk_space.custom, root_size))];
        let free = sys_rest.saturating_sub(root_size);
        if app.disk_space.custom && free > 0 {
            parts.push(format!("{} {}", s.space_free, size_label(free)));
        }
        parts.push("EFI 1 GiB".to_string());
        y += 1;
        layout_lines(buf, area, &mut y, parts, theme);
        root_focus.1 = y - area.y;
    }
    if let (Some(hd), Some((rows, Some(home_size)))) = (home, home_group) {
        let mut parts = vec![format!("/home {}", gib_or_size(app.disk_space.home_custom, home_size))];
        let free = hd.size_bytes.saturating_sub(home_size);
        if app.disk_space.home_custom && free > 0 {
            parts.push(format!("{} {}", s.space_free, size_label(free)));
        }
        if root.size.is_none() {
            y += 1;
        }
        layout_lines(buf, area, &mut y, parts, theme);
        home_group = Some(((rows.0, y - area.y), Some(home_size)));
    }
    match focused(app).part() {
        Some(Part::Root) => focus = root_focus,
        Some(Part::Home) => focus = home_group.map_or(focus, |(rows, _)| rows),
        None => {}
    }
    focus
}

/// A typed size reads as typed (`200 GiB`); the whole disk in binary units (`1.8 TiB`).
fn gib_or_size(typed: bool, bytes: u64) -> String {
    if typed { format!("{} GiB", bytes >> 30) } else { size_label(bytes) }
}
