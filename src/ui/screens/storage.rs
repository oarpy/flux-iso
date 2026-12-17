//! Step 5: file system, encryption and bootloader.

use super::{radio_row, text, toggle_row};
use crate::i18n::Strings;
use crate::plan::validate::{Problem, passphrase_problems};
use crate::plan::{Bootloader, Filesystem, StepId};
use crate::ui::app::App;
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, SUCCESS, Theme, VIOLET};
use crate::ui::widgets::TextInput;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    pub cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The file system group (Btrfs / ext4): one stop, the choice is a separate action.
    Fs,
    Encrypt,
    Passphrase,
    Repeat,
    Boot,
}

fn stops(app: &App) -> Vec<Stop> {
    let mut out = vec![Stop::Fs, Stop::Encrypt];
    if app.draft.encrypt {
        out.extend([Stop::Passphrase, Stop::Repeat]);
    }
    out.push(Stop::Boot);
    out
}

/// A passphrase field has the focus, so typed or pasted text goes into it.
pub fn typing(app: &App) -> bool {
    let stops = stops(app);
    matches!(stops[app.storage.cursor.min(stops.len() - 1)], Stop::Passphrase | Stop::Repeat)
}

pub fn enter(app: &mut App) {
    app.storage.cursor = 0;
}

fn problems(app: &App) -> Vec<Problem> {
    passphrase_problems(app.draft.encrypt, &app.secrets)
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let stops = stops(app);
    app.storage.cursor = app.storage.cursor.min(stops.len() - 1);
    let here = stops[app.storage.cursor];
    match key.code {
        // Moving only moves the focus; choosing is Left/Right, Space or Enter on a group.
        KeyCode::Up | KeyCode::Down => {
            super::move_cursor(&mut app.storage.cursor, stops.len(), key);
        }
        KeyCode::Left | KeyCode::Right => {
            let first = key.code == KeyCode::Left;
            match here {
                Stop::Fs => app.draft.filesystem = if first { Filesystem::Btrfs } else { Filesystem::Ext4 },
                Stop::Encrypt => app.draft.encrypt = first,
                Stop::Boot => app.draft.bootloader = if first { Bootloader::SystemdBoot } else { Bootloader::Grub },
                _ => {}
            }
        }
        KeyCode::Char(' ') | KeyCode::Enter if here == Stop::Fs => {
            app.draft.filesystem =
                if app.draft.filesystem == Filesystem::Btrfs { Filesystem::Ext4 } else { Filesystem::Btrfs };
        }
        KeyCode::Char(' ') | KeyCode::Enter if here == Stop::Encrypt => app.draft.encrypt = !app.draft.encrypt,
        KeyCode::Char(' ') if here == Stop::Boot => {
            app.draft.bootloader =
                if app.draft.bootloader == Bootloader::Grub { Bootloader::SystemdBoot } else { Bootloader::Grub };
        }
        KeyCode::Char(c) if matches!(here, Stop::Passphrase | Stop::Repeat) => field(app, here).push(c),
        KeyCode::Backspace if matches!(here, Stop::Passphrase | Stop::Repeat) => {
            field(app, here).pop();
        }
        KeyCode::Enter | KeyCode::Tab => {
            if let Some(p) = problems(app).first() {
                let s = app.strings();
                let why = if *p == Problem::PassphraseTooShort { s.toast_pass_short } else { s.toast_pass_mismatch };
                app.toast = Some(why.to_string());
            } else if key.code == KeyCode::Enter {
                app.next(StepId::Storage);
            } else {
                return false;
            }
        }
        _ => return false,
    }
    true
}

fn field(app: &mut App, stop: Stop) -> &mut String {
    if stop == Stop::Passphrase { &mut app.secrets.passphrase } else { &mut app.secrets.passphrase_again }
}

fn section(buf: &mut Buffer, area: Rect, y: u16, label: &str, theme: &Theme) {
    text(buf, area, area.x + 1, y, area.width as usize - 1, &label.to_uppercase(), theme.bold(VIOLET));
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    let stops = stops(app);
    let focus = stops[app.storage.cursor.min(stops.len() - 1)];
    let d = &app.draft;
    text(buf, area, area.x, area.y, w, s.step_names[4], Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.storage_sub, theme.fg(MUTED));

    let mut y = area.y + 3;
    section(buf, area, y, s.fs_section, theme);
    for (fs, desc) in [(Filesystem::Btrfs, s.fs_btrfs_desc), (Filesystem::Ext4, s.fs_ext4_desc)] {
        y += 1;
        let here = focus == Stop::Fs && d.filesystem == fs;
        radio_row(buf, Rect::new(area.x, y, area.width, 1), theme, fs.label(), here, d.filesystem == fs);
        text(buf, area, area.x + 14, y, w.saturating_sub(14), desc, theme.fg(DIM));
    }

    y += 2;
    section(buf, area, y, s.enc_section, theme);
    y += 1;
    toggle_row(buf, area, y, theme, &[s.enc_on, s.enc_off], usize::from(!d.encrypt), focus == Stop::Encrypt);
    if d.encrypt {
        let found = problems(app);
        let sec = &app.secrets;
        let rows =
            [(Stop::Passphrase, s.pass_label, &sec.passphrase), (Stop::Repeat, s.pass_again, &sec.passphrase_again)];
        for (stop, label, value) in rows {
            y += 1;
            let input = TextInput { label, value, masked: true, focused: focus == stop, label_width: 10 };
            input.render(Rect::new(area.x + 1, y, 38.min(area.width), 1), buf, theme);
            if focus == stop {
                buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
            }
            let note = match stop {
                Stop::Passphrase if found.contains(&Problem::PassphraseTooShort) && !value.is_empty() => {
                    Some((s.pass_short, DANGER))
                }
                Stop::Repeat if found.contains(&Problem::PassphraseMismatch) && !value.is_empty() => {
                    Some((s.pass_mismatch, DANGER))
                }
                Stop::Repeat if found.is_empty() && !value.is_empty() => Some((s.pass_match, SUCCESS)),
                _ => None,
            };
            if let Some((msg, color)) = note {
                // Beside the input when there is room, else on the line under it.
                if w >= 41 + unicode_width::UnicodeWidthStr::width(msg) {
                    text(buf, area, area.x + 41, y, w - 41, msg, theme.fg(color));
                } else {
                    y += 1;
                    text(buf, area, area.x + 3, y, w - 3, msg, theme.fg(color));
                }
            }
        }
        // The reminder gives way to the notes and the bootloader on a short screen.
        let warn = super::wrap(s.enc_warn, w - 3);
        if y + warn.len() as u16 + 3 < area.y + area.height {
            for line in warn {
                y += 1;
                text(buf, area, area.x + 3, y, w - 3, &line, theme.fg(DIM));
            }
        }
    }

    y += 2;
    section(buf, area, y, s.boot_section, theme);
    y += 1;
    let boot = [Bootloader::SystemdBoot.label(), Bootloader::Grub.label()];
    toggle_row(buf, area, y, theme, &boot, usize::from(d.bootloader == Bootloader::Grub), focus == Stop::Boot);
}
