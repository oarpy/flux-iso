//! Step 9: everything chosen, row by row, with what is still wrong and the buttons that end the wizard.

use super::disk::{reason, title};
use super::{text, wrap};
use crate::i18n::Strings;
use crate::mode::Mode;
use crate::plan::validate::{Problem, passphrase_problems, password_problems, validate_plan};
use crate::plan::{DiskId, Distro, Plan, StepId};
use crate::probe::disks::{Availability, Disk};
use crate::probe::gpu::NvidiaStatus;
use crate::probe::system::CpuLevel;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, Rgb, Theme, WARN};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use std::path::PathBuf;

const LABEL_WIDTH: u16 = 15;
const BUTTONS: usize = 3;
const DEFAULT_PLAN_FILE: &str = "flux-iso-plan.json";

#[derive(Debug, Default)]
pub struct State {
    /// Index into [`rows`].
    pub cursor: usize,
    /// Focus is on the buttons instead of the rows.
    pub buttons: bool,
    /// 0 = install / save and exit, 1 = save plan, 2 = quit.
    pub button: usize,
}

struct Row {
    step: StepId,
    label: &'static str,
    value: String,
    tone: Option<Rgb>,
    notes: Vec<(String, Rgb)>,
}

/// Everything that stops an install: the plan against the machine and the mode, then the secrets.
pub fn problems(app: &App) -> Vec<Problem> {
    let d = &app.draft;
    let mut out = d.to_plan().map(|p| validate_plan(&p, &app.inv, &app.mode)).unwrap_or_default();
    out.extend(password_problems(&app.secrets));
    out.extend(passphrase_problems(d.encrypt, &app.secrets));
    out
}

/// Install or export is allowed: nothing is missing and nothing is wrong.
pub fn ready(app: &App) -> bool {
    app.draft.missing().is_empty() && problems(app).is_empty() && !blocked_real(app)
}

/// A real install without `--experimental-install`.
fn blocked_real(app: &App) -> bool {
    app.mode == Mode::Real && !app.allow_real_install
}

fn disk<'a>(app: &'a App, id: &DiskId) -> Option<&'a Disk> {
    app.inv.disks.iter().find(|d| &d.id == id)
}

fn id_tail(id: &DiskId) -> &str {
    id.0.rsplit('/').next().unwrap_or(&id.0)
}

fn problem_text(app: &App, p: &Problem, s: &Strings) -> String {
    match p {
        Problem::BadHostname => s.prob_hostname.into(),
        Problem::BadUsername => s.prob_username.into(),
        Problem::ReservedUsername => s.prob_reserved.into(),
        Problem::DiskNotFound(id) => Strings::with_n(s.prob_disk_not_found, id_tail(id)),
        Problem::DiskInUse(id, why) => with_model(app, id, reason(&Availability::InUse(why.clone()), s)),
        Problem::DiskExcluded(id, why) => with_model(app, id, reason(&Availability::Excluded(why.clone()), s)),
        Problem::HomeSameAsSystem => s.prob_home_same.into(),
        Problem::RootTooSmall => s.prob_root_small.into(),
        Problem::RootTooLarge => s.prob_root_large.into(),
        Problem::UnknownLocale => s.prob_locale.into(),
        Problem::UnknownKeymap => s.prob_keymap.into(),
        Problem::UnknownTimezone => s.prob_timezone.into(),
        Problem::UnknownApp(name) => Strings::with_n(s.prob_app, name),
        Problem::PasswordEmpty => s.sum_password_missing.into(),
        Problem::PasswordMismatch => s.prob_password_mismatch.into(),
        Problem::PassphraseTooShort => s.prob_pass_short.into(),
        Problem::PassphraseMismatch => s.prob_pass_mismatch.into(),
    }
}

/// The reason, with the model in front when it is not the system disk (so `/home` is told apart).
fn with_model(app: &App, id: &DiskId, why: Option<String>) -> String {
    let why = why.unwrap_or_default();
    if app.draft.system_disk.as_ref() == Some(id) {
        return why;
    }
    let name = disk(app, id).map(title).unwrap_or_else(|| id_tail(id).to_string());
    format!("{name}: {why}")
}

fn cpu_level(level: CpuLevel) -> &'static str {
    match level {
        CpuLevel::X86_64 => "x86-64",
        CpuLevel::V3 => "x86-64-v3",
        CpuLevel::V4 => "x86-64-v4",
    }
}

fn disk_value(app: &App, id: &DiskId, s: &Strings) -> (String, Option<Rgb>) {
    match disk(app, id) {
        Some(d) => (format!("{}  {}", title(d), s.sum_wipe), Some(DANGER)),
        None => (id_tail(id).to_string(), Some(DANGER)),
    }
}

fn rows(app: &App, s: &Strings) -> Vec<Row> {
    let d = &app.draft;
    let found = problems(app);
    let mut out = Vec::new();
    let push = |out: &mut Vec<Row>, step: StepId, label: &'static str, value: Option<String>, tone: Option<Rgb>| {
        let (value, tone) = match value {
            Some(v) => (v, tone),
            None => (s.sum_missing.to_string(), Some(WARN)),
        };
        let mut notes: Vec<(String, Rgb)> = Vec::new();
        for p in found.iter().filter(|p| p.step() == step) {
            let text = problem_text(app, p, s);
            let tone = if matches!(p, Problem::PasswordEmpty | Problem::PassphraseTooShort) && empty_secret(app, p) {
                WARN
            } else {
                DANGER
            };
            notes.push((text, tone));
        }
        out.push(Row { step, label, value, tone, notes });
    };
    let labels = &s.sum_labels;
    push(
        &mut out,
        StepId::Distro,
        labels[0],
        d.distro.map(|x| match x {
            Distro::Cachyos => format!("{} · linux-cachyos · {}", x.label(), cpu_level(app.inv.cpu_level)),
            Distro::Arch => format!("{} · linux", x.label()),
        }),
        None,
    );
    push(
        &mut out,
        StepId::Locale,
        labels[1],
        d.locale.as_ref().zip(d.keymap.as_ref()).map(|(l, k)| format!("{l} · {} {k}", s.sum_keyboard)),
        None,
    );
    push(&mut out, StepId::Timezone, labels[2], d.timezone.clone(), None);
    match &d.system_disk {
        Some(id) => {
            let (v, tone) = disk_value(app, id, s);
            push(&mut out, StepId::Disk, labels[3], Some(v), tone);
        }
        None => push(&mut out, StepId::Disk, labels[3], None, None),
    }
    if let Some(id) = &d.home_disk {
        let (v, tone) = disk_value(app, id, s);
        // Home problems already show under the system disk row (same step); keep this row clean.
        push(&mut out, StepId::Disk, labels[4], Some(v), tone);
        out.last_mut().expect("just pushed").notes.clear();
    }
    let storage = {
        let mut parts = vec![d.filesystem.label().to_lowercase()];
        if d.encrypt {
            parts.push(s.sum_encrypted.to_string());
        }
        parts.push(d.bootloader.label().to_string());
        if let Some(gib) = d.root_size_gib {
            parts.push(Strings::with_n(s.sum_root, gib));
        }
        parts.join(" · ")
    };
    push(&mut out, StepId::Storage, labels[5], d.system_disk.as_ref().map(|_| storage), None);
    push(
        &mut out,
        StepId::User,
        labels[6],
        d.username.as_ref().zip(d.hostname.as_ref()).map(|(u, h)| format!("{u} @ {h}")),
        None,
    );
    push(&mut out, StepId::Compositor, labels[7], d.compositor.map(|c| c.label().to_string()), None);
    let apps = if d.optional_pkgs.is_empty() {
        s.sum_no_apps.to_string()
    } else {
        d.optional_pkgs.iter().map(|n| app_label(app, n)).collect::<Vec<_>>().join(", ")
    };
    push(&mut out, StepId::Apps, labels[8], Some(apps), None);
    let (gpu, tone) = gpu_value(app, s);
    // The GPU belongs to no step: Enter on it leaves the screen where it is.
    out.push(Row { step: StepId::Summary, label: s.sum_gpu, value: gpu, tone, notes: Vec::new() });
    out
}

/// What the GPU row says, with its tone: what will be installed for the graphics card.
fn gpu_value(app: &App, s: &Strings) -> (String, Option<Rgb>) {
    match &app.inv.nvidia {
        NvidiaStatus::Supported(name) => {
            let driver = match app.draft.distro {
                Some(Distro::Arch) => s.gpu_driver_open,
                _ => s.gpu_driver_chwd,
            };
            (format!("{name} · {driver}"), None)
        }
        NvidiaStatus::PreTuring(name) => (format!("{name} · {}", s.gpu_pre_turing), Some(WARN)),
        NvidiaStatus::Unknown(_) => (s.gpu_unknown.to_string(), Some(WARN)),
        NvidiaStatus::Absent => {
            let name = app.inv.gpus.first().map(|g| super::welcome::short_gpu(g)).unwrap_or("-");
            (format!("{name} · {}", s.gpu_no_extra), None)
        }
    }
}

/// Whether an empty-password style problem is just "not typed yet" rather than wrong.
fn empty_secret(app: &App, p: &Problem) -> bool {
    match p {
        Problem::PasswordEmpty => true,
        Problem::PassphraseTooShort => app.secrets.passphrase.is_empty(),
        _ => false,
    }
}

fn app_label(app: &App, name: &str) -> String {
    app.inv
        .apps
        .categories
        .iter()
        .flat_map(|c| &c.apps)
        .find(|a| a.name == name)
        .map(|a| a.label.clone())
        .unwrap_or_else(|| name.to_string())
}

fn primary_label(app: &App, s: &Strings) -> &'static str {
    if app.export_to.is_some() { s.btn_save_exit } else { s.btn_install }
}

/// Where `Guardar plan` writes.
fn plan_path(app: &App) -> PathBuf {
    app.export_to.clone().unwrap_or_else(|| PathBuf::from(DEFAULT_PLAN_FILE))
}

fn save_plan(app: &mut App) {
    let s = app.strings();
    let Some(plan) = app.draft.to_plan() else {
        app.toast = Some(s.toast_incomplete.to_string());
        return;
    };
    let path = plan_path(app);
    app.toast = Some(match plan.save(&path) {
        Ok(()) => Strings::with_n(s.toast_plan_saved, path.display()),
        Err(e) => Strings::with_n(s.toast_plan_save_failed, e),
    });
}

/// The primary button: export right away, or ask to confirm the erase.
fn primary(app: &mut App) -> Outcome {
    let s = app.strings();
    let plan: Option<Plan> = if ready(app) { app.draft.to_plan() } else { None };
    let Some(plan) = plan else {
        let why = if app.draft.missing().is_empty() { s.toast_fix_summary } else { s.toast_incomplete };
        app.toast = Some(why.to_string());
        return Outcome::Continue;
    };
    if app.export_to.is_some() {
        return Outcome::Export(plan);
    }
    app.confirm.typed.clear();
    app.screen = Screen::ConfirmErase;
    Outcome::Continue
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    let rows_len = rows(app, app.strings()).len();
    app.summary.cursor = app.summary.cursor.min(rows_len - 1);
    match key.code {
        KeyCode::Char('s') => save_plan(app),
        KeyCode::Esc => app.screen = Screen::Leave(Box::new(Screen::Step(StepId::Summary))),
        KeyCode::Tab => app.summary.buttons = !app.summary.buttons,
        KeyCode::Up if app.summary.buttons => app.summary.buttons = false,
        KeyCode::Left if app.summary.buttons => app.summary.button = app.summary.button.saturating_sub(1),
        KeyCode::Right if app.summary.buttons => app.summary.button = (app.summary.button + 1).min(BUTTONS - 1),
        KeyCode::Up | KeyCode::Down => {
            super::move_cursor(&mut app.summary.cursor, rows_len, key);
        }
        KeyCode::Enter if app.summary.buttons => match app.summary.button {
            0 => return primary(app),
            1 => save_plan(app),
            _ => app.screen = Screen::Leave(Box::new(Screen::Step(StepId::Summary))),
        },
        KeyCode::Enter => {
            let step = rows(app, app.strings())[app.summary.cursor].step;
            if step == StepId::Summary {
                return Outcome::Continue;
            }
            app.return_to_summary = true;
            app.go(step);
        }
        _ => {}
    }
    Outcome::Continue
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.sum_title, Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.sum_sub, theme.fg(MUTED));

    let bottom = area.y + area.height.saturating_sub(1);
    let top = area.y + 3;
    let region = bottom.saturating_sub(top + 1) as usize;
    let value_x = area.x + 2 + LABEL_WIDTH;
    let value_w = (area.x + area.width).saturating_sub(value_x) as usize;

    // Every row becomes lines; remember where the cursor row sits so it can be scrolled into view.
    struct Line {
        text: String,
        style: Style,
        row: usize,
        first: bool,
    }
    let rows = rows(app, s);
    let mut lines: Vec<Line> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let style = row.tone.map(|c| theme.fg(c)).unwrap_or_default();
        for (n, part) in wrap(&row.value, value_w).into_iter().enumerate() {
            lines.push(Line { text: part, style, row: i, first: n == 0 });
        }
        for (note, tone) in &row.notes {
            for part in wrap(note, value_w.saturating_sub(2)) {
                lines.push(Line { text: format!("↳ {part}"), style: theme.fg(*tone), row: i, first: false });
            }
        }
    }
    // The buttons sit under the rows when they fit, else at the bottom of the screen.
    let warn = if blocked_real(app) { wrap(s.need_experimental, w.saturating_sub(2)) } else { Vec::new() };
    let buttons_y = (top + lines.len() as u16 + 1 + warn.len() as u16).min(bottom);
    let cursor = app.summary.cursor.min(rows.len() - 1);
    let first_of = lines.iter().position(|l| l.row == cursor).unwrap_or(0);
    let last_of = lines.iter().rposition(|l| l.row == cursor).unwrap_or(0);
    let mut offset = 0;
    if last_of + 1 > region {
        offset = (last_of + 1 - region).min(first_of);
    }
    for (n, line) in lines.iter().skip(offset).take(region).enumerate() {
        let y = top + n as u16;
        if line.first {
            let focused = line.row == cursor && !app.summary.buttons;
            let label_style = if focused { theme.bold(CYAN) } else { theme.fg(MUTED) };
            if focused {
                buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
            }
            text(buf, area, area.x + 2, y, LABEL_WIDTH as usize, rows[line.row].label, label_style);
        }
        text(buf, area, value_x, y, value_w, &line.text, line.style);
    }
    if offset > 0 {
        text(buf, area, area.x + area.width - 1, top, 1, "↑", theme.fg(DIM));
    }
    if offset + region < lines.len() {
        text(buf, area, area.x + area.width - 1, top + region as u16 - 1, 1, "↓", theme.fg(DIM));
    }

    for (n, part) in warn.iter().enumerate() {
        let y = (buttons_y as usize).saturating_sub(warn.len() - n) as u16;
        text(buf, area, area.x + 2, y, w.saturating_sub(2), part, theme.fg(WARN));
    }
    draw_buttons(app, area, buttons_y, buf, theme, s);
}

fn draw_buttons(app: &App, area: Rect, y: u16, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let labels = [primary_label(app, s), s.btn_save_plan, s.btn_quit];
    let mut x = area.x + 1;
    for (i, label) in labels.iter().enumerate() {
        let selected = i == app.summary.button;
        let disabled = i == 0 && !ready(app);
        let mark = if selected { "▶ " } else { "  " };
        let style = match (selected && app.summary.buttons, disabled) {
            (_, true) => theme.fg(DIM),
            (true, false) => theme.bold(CYAN),
            (false, false) => theme.fg(MUTED),
        };
        let mark_style = if selected && app.summary.buttons { theme.bold(CYAN) } else { theme.fg(DIM) };
        let used = text(buf, area, x, y, 2, mark, mark_style);
        x += used + text(buf, area, x + used, y, 24, label, style) + 2;
    }
}
