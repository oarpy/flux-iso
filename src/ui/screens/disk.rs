//! Step 4: the disk that will be erased.

use super::{radio_row, size_label, text};
use crate::i18n::Strings;
use crate::mode::Mode;
use crate::probe::disks::{Availability, Disk, Excluded, InUse};
use crate::ui::app::App;
use crate::ui::theme::{DANGER, DIM, MUTED, Theme, WARN};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    /// Index into [`listed`] (the disks that are not excluded).
    pub cursor: usize,
}

/// Disks the person can look at and move over: everything except the excluded ones, in probe order.
pub fn listed(app: &App) -> Vec<&Disk> {
    app.inv.disks.iter().filter(|d| !matches!(d.availability, Availability::Excluded(_))).collect()
}

fn excluded(app: &App) -> Vec<&Disk> {
    app.inv.disks.iter().filter(|d| matches!(d.availability, Availability::Excluded(_))).collect()
}

/// A busy disk can be chosen only when nothing will really be written.
pub fn selectable(d: &Disk, mode: Mode) -> bool {
    match d.availability {
        Availability::Available => true,
        Availability::InUse(_) => mode != Mode::Real,
        Availability::Excluded(_) => false,
    }
}

/// Why a disk is busy or excluded, in words.
pub fn reason(av: &Availability, s: &Strings) -> Option<String> {
    Some(match av {
        Availability::Available => return None,
        Availability::InUse(InUse::Mounted(m)) => Strings::with_n(s.disk_in_use_mounted, m),
        Availability::InUse(InUse::Swap) => s.disk_in_use_swap.to_string(),
        Availability::InUse(InUse::OpenVolume(v)) => Strings::with_n(s.disk_in_use_volume, v),
        Availability::InUse(InUse::InstallMedium) => s.disk_in_use_medium.to_string(),
        Availability::Excluded(Excluded::TooSmall) => s.disk_too_small.to_string(),
        Availability::Excluded(Excluded::ReadOnly) => s.disk_read_only.to_string(),
        Availability::Excluded(Excluded::NoStableId) => s.disk_no_id.to_string(),
    })
}

/// "Has: NTFS, FAT32" or "Empty".
pub fn contents_line(d: &Disk, s: &Strings) -> String {
    if d.contents.is_empty() {
        s.disk_empty.to_string()
    } else {
        let names: Vec<String> = d.contents.iter().map(|c| super::fs_name(c)).collect();
        Strings::with_n(s.disk_has, names.join(", "))
    }
}

/// The model, or the device path when the disk reports none.
pub fn title(d: &Disk) -> String {
    if d.model.is_empty() { d.dev.to_string_lossy().into_owned() } else { d.model.clone() }
}

fn transport(d: &Disk) -> String {
    match d.transport.as_str() {
        "" => "—".into(),
        "nvme" => "NVMe".into(),
        "sata" => "SATA".into(),
        other => other.to_uppercase(),
    }
}

/// "NVMe · 1.8 TiB · nvme-Samsung_…": the id is the link's file name.
pub fn detail_line(d: &Disk) -> String {
    let id = d.id.0.rsplit('/').next().unwrap_or(&d.id.0);
    format!("{} · {} · {id}", transport(d), size_label(d.size_bytes))
}

pub fn enter(app: &mut App) {
    let chosen = app.draft.system_disk.clone();
    let list = listed(app);
    let cursor = chosen
        .and_then(|id| list.iter().position(|d| d.id == id))
        .or_else(|| list.iter().position(|d| selectable(d, app.mode)))
        .unwrap_or(0);
    app.disk.cursor = cursor;
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let len = listed(app).len();
    if super::move_cursor(&mut app.disk.cursor, len, key) {
        return true;
    }
    if key.code != KeyCode::Enter {
        return false;
    }
    let pick = listed(app).get(app.disk.cursor).filter(|d| selectable(d, app.mode)).map(|d| d.id.clone());
    match pick {
        Some(id) => {
            if app.draft.system_disk.as_ref() != Some(&id) {
                // The old size was for another disk.
                app.draft.root_size_gib = None;
            }
            if app.draft.home_disk.as_ref() == Some(&id) {
                app.draft.home_disk = None;
                app.draft.home_size_gib = None;
            }
            app.draft.system_disk = Some(id);
            super::disk_space::enter(app);
            app.screen = crate::ui::app::Screen::DiskSpace;
        }
        None => app.toast = Some(app.strings().toast_no_disk.to_string()),
    }
    true
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    let distro = app.draft.distro.map(|d| d.label()).unwrap_or("Linux");
    let title_text = Strings::with_n(s.disk_title, distro);
    text(buf, area, area.x, area.y, w, &title_text, Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.disk_sub, theme.fg(MUTED));
    let list = listed(app);
    let mut top = area.y + 3;
    if !list.iter().any(|d| selectable(d, app.mode)) {
        text(buf, area, area.x + 1, top, w - 1, s.disk_none_available, theme.bold(WARN));
        top += 2;
    }
    let sim = app.mode != Mode::Real;
    let lines = |d: &Disk| 3 + u16::from(sim && matches!(d.availability, Availability::InUse(_)));
    // Scroll so the block under the cursor is fully visible.
    let avail = (area.y + area.height).saturating_sub(top);
    let mut first = 0;
    while first < app.disk.cursor
        && list[first..=app.disk.cursor.min(list.len().saturating_sub(1))].iter().map(|d| lines(d) + 1).sum::<u16>()
            > avail
    {
        first += 1;
    }
    let mut y = top;
    for (i, d) in list.iter().enumerate().skip(first) {
        let ok = selectable(d, app.mode);
        let here = i == app.disk.cursor;
        let chosen = app.draft.system_disk.as_ref() == Some(&d.id);
        radio_row(buf, Rect::new(area.x, y, area.width, 1), theme, &title(d), here, (here && ok) || chosen);
        text(buf, area, area.x + 5, y + 1, w - 5, &detail_line(d), theme.fg(DIM));
        match reason(&d.availability, s) {
            None => {
                text(buf, area, area.x + 5, y + 2, w - 5, &contents_line(d, s), theme.fg(DIM));
            }
            Some(why) => {
                text(buf, area, area.x + 5, y + 2, w - 5, &why, theme.fg(DIM));
                if sim {
                    text(buf, area, area.x + 5, y + 3, w - 5, s.disk_in_use_sim, theme.fg(WARN));
                }
            }
        }
        y += lines(d) + 1;
    }
    // Disks that can never be chosen: dim, with the reason.
    for d in excluded(app) {
        let size = size_label(d.size_bytes);
        text(buf, area, area.x + 5, y, w - 5, &format!("{} · {size}", title(d)), theme.fg(DIM));
        let why = reason(&d.availability, s).unwrap_or_default();
        text(buf, area, area.x + 5, y + 1, w - 5, &why, theme.fg(DANGER));
        y += 3;
    }
}
