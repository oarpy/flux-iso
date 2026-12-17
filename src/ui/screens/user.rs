//! Step 6: computer name, user name and password.

use super::{text, wrap};
use crate::i18n::Strings;
use crate::plan::StepId;
use crate::plan::validate::{Problem, RESERVED_USERNAMES, valid_hostname, valid_username};
use crate::ui::app::App;
use crate::ui::theme::{CYAN, DANGER, MUTED, SUCCESS, Theme};
use crate::ui::widgets::TextInput;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

const DEFAULT_HOSTNAME: &str = "flux";
const FIELDS: usize = 4;
const LABEL_WIDTH: u16 = 18;

#[derive(Debug, Default)]
pub struct State {
    /// 0 = computer name, 1 = user, 2 = password, 3 = repeat.
    pub cursor: usize,
    pub hostname: String,
    pub username: String,
}

pub fn enter(app: &mut App) {
    app.user.cursor = 0;
    app.user.hostname = app.draft.hostname.clone().unwrap_or_else(|| DEFAULT_HOSTNAME.to_string());
    app.user.username = app.draft.username.clone().unwrap_or_default();
}

/// What is wrong with the form as typed, in field order.
fn problems(app: &App) -> Vec<Problem> {
    let (u, sec) = (&app.user, &app.secrets);
    let mut out = Vec::new();
    if !valid_hostname(&u.hostname) {
        out.push(Problem::BadHostname);
    }
    if RESERVED_USERNAMES.contains(&u.username.as_str()) {
        out.push(Problem::ReservedUsername);
    } else if !valid_username(&u.username) {
        out.push(Problem::BadUsername);
    }
    if sec.password.is_empty() {
        out.push(Problem::PasswordEmpty);
    } else if sec.password != sec.password_again {
        out.push(Problem::PasswordMismatch);
    }
    out
}

fn field_of(problem: &Problem) -> usize {
    match problem {
        Problem::BadHostname => 0,
        Problem::BadUsername | Problem::ReservedUsername => 1,
        Problem::PasswordEmpty => 2,
        _ => 3,
    }
}

fn buffer(app: &mut App) -> &mut String {
    match app.user.cursor {
        0 => &mut app.user.hostname,
        1 => &mut app.user.username,
        2 => &mut app.secrets.password,
        _ => &mut app.secrets.password_again,
    }
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Tab => app.user.cursor = (app.user.cursor + 1) % FIELDS,
        KeyCode::Down => app.user.cursor = (app.user.cursor + 1).min(FIELDS - 1),
        KeyCode::Up => app.user.cursor = app.user.cursor.saturating_sub(1),
        KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => buffer(app).push(c),
        KeyCode::Backspace => {
            buffer(app).pop();
        }
        KeyCode::Enter => match problems(app).first() {
            Some(p) => {
                let s = app.strings();
                app.user.cursor = field_of(p);
                let why = match p {
                    Problem::PasswordEmpty => s.toast_password_empty,
                    Problem::PasswordMismatch => s.toast_password_mismatch,
                    _ => s.toast_fix_fields,
                };
                app.toast = Some(why.to_string());
            }
            None => {
                app.draft.hostname = Some(app.user.hostname.clone());
                app.draft.username = Some(app.user.username.clone());
                app.next(StepId::User);
            }
        },
        _ => return false,
    }
    true
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.user_title, Style::default().add_modifier(Modifier::BOLD));
    let sub = wrap(s.user_sub, w);
    for (i, line) in sub.iter().enumerate() {
        text(buf, area, area.x, area.y + 1 + i as u16, w, line, theme.fg(MUTED));
    }
    let top = area.y + 2 + sub.len() as u16;

    let (u, sec) = (&app.user, &app.secrets);
    let rows = [
        (s.host_label, &u.hostname, false),
        (s.user_label, &u.username, false),
        (s.password_label, &sec.password, true),
        (s.pass_again, &sec.password_again, true),
    ];
    for (i, (label, value, masked)) in rows.into_iter().enumerate() {
        let y = top + i as u16;
        let focused = app.user.cursor == i;
        let input = TextInput { label, value, masked, focused, label_width: LABEL_WIDTH };
        input.render(Rect::new(area.x + 1, y, area.width - 1, 1), buf, theme);
        if focused {
            buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
        }
    }

    // Rules and mismatches go under the fields, wrapped, so they fit even at 80x24.
    let mut y = top + FIELDS as u16 + 1;
    let found = problems(app);
    let mut notes: Vec<(&str, _)> = Vec::new();
    if found.contains(&Problem::BadHostname) && !u.hostname.is_empty() {
        notes.push((s.hostname_rule, DANGER));
    }
    if found.contains(&Problem::ReservedUsername) {
        notes.push((s.username_reserved, DANGER));
    } else if found.contains(&Problem::BadUsername) && !u.username.is_empty() {
        notes.push((s.username_rule, DANGER));
    }
    if !sec.password_again.is_empty() {
        if found.contains(&Problem::PasswordMismatch) {
            notes.push((s.password_mismatch, DANGER));
        } else if !sec.password.is_empty() {
            notes.push((s.pass_match, SUCCESS));
        }
    }
    for (msg, color) in notes {
        for line in wrap(msg, w - 3) {
            text(buf, area, area.x + 3, y, w - 3, &line, theme.fg(color));
            y += 1;
        }
    }
}
