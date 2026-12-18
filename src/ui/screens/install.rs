//! The install in progress (`Installing`) and the stop after a failure (`Failed`): the 14 steps on the left,
//! the current step and the engine's output on the right, or the whole log.

use super::text;
use crate::engine::{Failure, Progress, Step};
use crate::i18n::Strings;
use crate::plan::Plan;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, RULE, SUCCESS, Theme, VIOLET};
use crate::ui::widgets::{HEADER_HEIGHT, comet_bar, header, key_bar, progress_bar};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Style;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Lines of engine output kept for the screen (the log file has everything).
const TAIL_LINES: usize = 500;
/// Width of the steps rail: wide enough for the longest step name beside its time at 80 columns.
const RAIL_WIDTH: u16 = 42;
/// Columns of a step name next to a four- or five-digit time.
const NAME_WIDTH: usize = 32;
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const FAILED_BUTTONS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Pending,
    Running,
    Done(Duration),
    Failed,
}

#[derive(Debug)]
pub struct State {
    pub steps: [StepState; 14],
    pub current: Option<Step>,
    pub tail: VecDeque<String>,
    pub log_path: Option<PathBuf>,
    pub failure: Option<Failure>,
    pub total: Option<Duration>,
    pub elapsed: Duration,
    pub show_log: bool,
    /// Lines the full log is scrolled up from its end (0 follows the output).
    pub scroll: usize,
    /// The focused button of `Failed` and `Done`.
    pub button: usize,
    /// The "remove the USB" question on `Done`.
    pub confirm_reboot: bool,
    /// What the engine was given: on `Done` the new system is still mounted, and this says how to release it.
    pub plan: Option<Plan>,
    /// "Install Flux now" on `Done`.
    pub flux: FluxNow,
}

/// Whether Flux was installed from the final screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FluxNow {
    /// Not tried: the first boot installs it.
    #[default]
    Later,
    Installed,
    /// Tried, and Flux's installer did not finish: the first boot installs it.
    Missing,
}

impl Default for State {
    fn default() -> State {
        State {
            steps: [StepState::Pending; 14],
            current: None,
            tail: VecDeque::new(),
            log_path: None,
            failure: None,
            total: None,
            elapsed: Duration::ZERO,
            show_log: false,
            scroll: 0,
            button: 0,
            confirm_reboot: false,
            plan: None,
            flux: FluxNow::Later,
        }
    }
}

impl State {
    pub fn new(log_path: Option<PathBuf>) -> State {
        State { log_path, ..State::default() }
    }

    /// Spinner / comet animation frame.
    fn frame(&self) -> usize {
        (self.elapsed.as_millis() / 80) as usize
    }
}

/// Weight of the finished steps over the total, 0.0 to 1.0.
pub fn ratio(state: &State) -> f32 {
    let done: u32 =
        Step::ALL.iter().filter(|s| matches!(state.steps[s.index()], StepState::Done(_))).map(|s| s.weight()).sum();
    let total: u32 = Step::ALL.iter().map(|s| s.weight()).sum();
    done as f32 / total as f32
}

/// `0:02`, `12:30`, `1:02:03`.
pub fn mmss(d: Duration) -> String {
    let secs = d.as_secs();
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Fold an engine event into the state; the screen it moves the app to, if any.
pub fn apply(state: &mut State, p: Progress) -> Option<Screen> {
    match p {
        Progress::Started(step) => {
            state.steps[step.index()] = StepState::Running;
            state.current = Some(step);
        }
        Progress::Line(line) => {
            if state.tail.len() == TAIL_LINES {
                state.tail.pop_front();
            }
            state.tail.push_back(line);
            if state.scroll > 0 {
                // Keep the lines being read where they are.
                state.scroll = (state.scroll + 1).min(TAIL_LINES);
            }
        }
        Progress::Finished(step, took) => state.steps[step.index()] = StepState::Done(took),
        Progress::Erased(_) => {}
        Progress::Failed(failure) => {
            state.steps[failure.step.index()] = StepState::Failed;
            state.current = Some(failure.step);
            state.failure = Some(failure);
            state.show_log = false;
            state.scroll = 0;
            state.button = 0;
            return Some(Screen::Failed);
        }
        Progress::Done(total) => {
            state.total = Some(total);
            state.current = None;
            state.button = 0;
            return Some(Screen::Done);
        }
    }
    None
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    let failed = app.screen == Screen::Failed;
    let st = &mut app.install;
    match key.code {
        KeyCode::Char('l') => {
            st.show_log = !st.show_log;
            st.scroll = 0;
        }
        KeyCode::Esc if st.show_log => {
            st.show_log = false;
            st.scroll = 0;
        }
        KeyCode::Up if st.show_log => st.scroll = (st.scroll + 1).min(st.tail.len().saturating_sub(1)),
        KeyCode::Down if st.show_log => st.scroll = st.scroll.saturating_sub(1),
        KeyCode::Left if failed && !st.show_log => st.button = st.button.saturating_sub(1),
        KeyCode::Right if failed && !st.show_log => st.button = (st.button + 1).min(FAILED_BUTTONS - 1),
        KeyCode::Enter if failed && !st.show_log => match st.button {
            0 => return Outcome::Retry,
            1 => {
                st.show_log = true;
                st.scroll = 0;
            }
            _ => return Outcome::Quit,
        },
        _ => {}
    }
    Outcome::Continue
}

/// `text` broken into lines of at most `width` columns; a word longer than that is split.
pub fn wrap_hard(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(line) = lines.last_mut()
            && line.width() + 1 + word.width() <= width
        {
            line.push(' ');
            line.push_str(word);
            continue;
        }
        let mut chunk = String::new();
        for c in word.chars() {
            if chunk.width() + c.width().unwrap_or(0) > width {
                lines.push(std::mem::take(&mut chunk));
            }
            chunk.push(c);
        }
        lines.push(chunk);
    }
    lines
}

/// What `chrome` shows besides the fixed parts.
pub struct Chrome<'a> {
    pub title: &'a str,
    pub clock: Duration,
    pub ratio: f32,
    pub keys: &'a [(&'a str, &'a str)],
    /// Show the log path at the right of the key bar (unless a toast or the simulation badge takes it).
    pub log_path: bool,
}

/// Header, progress bar and footer shared by the three screens; returns the body.
pub fn chrome(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, c: &Chrome) -> Rect {
    let distro = app.draft.distro.map(|d| d.label()).unwrap_or("—");
    let subtitle = format!("◆ {distro}  ·  {}  ·  {}%", mmss(c.clock), (c.ratio * 100.0).round() as u32);
    header(Rect::new(0, 0, area.width, HEADER_HEIGHT), buf, theme, c.title, &subtitle, app.sim_badge());
    progress_bar(Rect::new(0, HEADER_HEIGHT, area.width, 1), buf, theme, c.ratio);
    for x in 1..area.width - 1 {
        buf[(x, area.height - 2)].set_char('─').set_style(theme.fg(RULE));
    }
    let bar = Rect::new(0, area.height - 1, area.width, 1);
    let path = app.install.log_path.as_ref().filter(|_| c.log_path);
    match (app.toast.as_deref().or(app.sim_badge()), path) {
        (None, Some(path)) => {
            key_bar(bar, buf, theme, c.keys, None);
            let path = path.display().to_string();
            let w = path.width().min(area.width as usize / 2);
            text(buf, bar, area.width - 1 - w as u16, bar.y, w, &path, theme.fg(DIM));
        }
        (right, _) => key_bar(bar, buf, theme, c.keys, right),
    }
    let body_y = HEADER_HEIGHT + 2;
    Rect::new(0, body_y, area.width, area.height.saturating_sub(body_y + 2))
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let st = &app.install;
    let failed = app.screen == Screen::Failed;
    let distro = app.draft.distro.map(|d| d.label()).unwrap_or("—");
    let title = Strings::with_n(if app.sim_badge().is_some() { s.inst_title_sim } else { s.inst_title }, distro);
    let keys: Vec<(&str, &str)> = match (st.show_log, failed) {
        (true, _) => vec![("↑↓", s.key_scroll), ("l", s.key_back)],
        (false, true) => vec![("←→", s.key_switch), ("Enter", s.key_accept), ("l", s.key_full_log)],
        (false, false) => vec![("l", s.key_full_log)],
    };
    let body = chrome(
        app,
        area,
        buf,
        theme,
        &Chrome { title: &title, clock: st.elapsed, ratio: ratio(st), keys: &keys, log_path: true },
    );
    if st.show_log {
        draw_full_log(st, body, buf, theme, s);
        return;
    }
    let rail = Rect::new(0, body.y, RAIL_WIDTH, body.height);
    draw_rail(st, rail, buf, theme, s);
    for y in body.y..body.y + body.height {
        buf[(RAIL_WIDTH, y)].set_char('│').set_style(theme.fg(RULE));
    }
    let x = RAIL_WIDTH + 2;
    let pane = Rect::new(x, body.y, area.width.saturating_sub(x + 1), body.height);
    if failed {
        draw_failed(st, pane, buf, theme, s);
    } else {
        draw_running(st, pane, buf, theme, s);
    }
}

fn draw_rail(st: &State, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let time_w = st
        .steps
        .iter()
        .filter_map(|x| if let StepState::Done(d) = x { Some(mmss(*d).width()) } else { None })
        .max()
        .unwrap_or(0);
    let name_w = NAME_WIDTH - time_w.saturating_sub(5);
    let rows: Vec<Vec<String>> = s.install_steps.iter().map(|n| wrap_hard(n, name_w)).collect();
    let needed: usize = rows.iter().map(Vec::len).sum();
    let mut y = area.y;
    if needed + 2 <= area.height as usize {
        text(buf, area, area.x + 1, y, area.width as usize, s.steps_title, theme.bold(MUTED));
        let n = st.current.map(|c| c.index() + 1).unwrap_or(0);
        let count = format!("{n}/14 ");
        text(buf, area, area.x + area.width - count.width() as u16, y, count.width(), &count, theme.fg(MUTED));
        for x in area.x + 1..area.x + area.width - 1 {
            buf[(x, y + 1)].set_char('─').set_style(theme.fg(RULE));
        }
        y += 2;
    }
    let frame = st.frame();
    for (i, lines) in rows.iter().enumerate() {
        let (mark, mark_style, name_style) = match st.steps[i] {
            StepState::Pending => ('○', theme.fg(DIM), theme.fg(DIM)),
            StepState::Running => (SPINNER[frame % 10], theme.fg(CYAN), theme.bold(CYAN)),
            StepState::Done(_) => ('●', theme.fg(SUCCESS), theme.fg(MUTED)),
            StepState::Failed => ('✕', theme.bold(DANGER), theme.bold(DANGER)),
        };
        text(buf, area, area.x + 1, y, 1, &mark.to_string(), mark_style);
        for (k, line) in lines.iter().enumerate() {
            text(buf, area, area.x + 3, y + k as u16, name_w, line, name_style);
        }
        if let StepState::Done(d) = st.steps[i] {
            let t = mmss(d);
            let x = area.x + area.width - 1 - t.width() as u16;
            text(buf, area, x, y, t.width(), &t, theme.fg(DIM));
        }
        y += lines.len() as u16;
    }
}

fn draw_running(st: &State, pane: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let step = st.current.unwrap_or(Step::Preflight);
    let count = s.step_of(step.index() + 1, 14);
    let mut chars = count.chars();
    let count = chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default();
    let heading = format!("{count} · {}", s.install_steps[step.index()]);
    let mut y = pane.y;
    for line in wrap_hard(&heading, pane.width as usize) {
        text(buf, pane, pane.x, y, pane.width as usize, &line, theme.bold(CYAN));
        y += 1;
    }
    comet_bar(Rect::new(pane.x, y, pane.width, 1), buf, theme, st.frame());
    y += 2;
    text(buf, pane, pane.x, y, pane.width as usize, s.inst_output, theme.bold(VIOLET));
    y += 1;
    tail_lines(st, pane, y, buf, theme);
}

/// The last lines of output from row `y` to the bottom of `pane`, one row each.
fn tail_lines(st: &State, pane: Rect, y: u16, buf: &mut Buffer, theme: &Theme) {
    let rows = (pane.y + pane.height).saturating_sub(y) as usize;
    let skip = st.tail.len().saturating_sub(rows);
    for (i, line) in st.tail.iter().skip(skip).enumerate() {
        text(buf, pane, pane.x, y + i as u16, pane.width as usize, line, theme.fg(DIM));
    }
}

fn draw_failed(st: &State, pane: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let width = pane.width as usize;
    let Some(failure) = &st.failure else { return };
    let title = Strings::with_n(s.fail_title, s.install_steps[failure.step.index()]);
    let title_lines = wrap_hard(&title, width);
    let disks = wrap_hard(s.fail_disks, width);
    let log_lines: Vec<String> = match &st.log_path {
        None => vec![],
        Some(path) => {
            let path = path.display().to_string();
            let one = Strings::with_n(s.fail_log, &path);
            if one.width() <= width {
                vec![one]
            } else {
                let label = s.fail_log.split("{}").next().unwrap_or("").trim();
                std::iter::once(label.to_string()).chain(wrap_hard(&path, width)).collect()
            }
        }
    };
    // Everything but the error and the output is fixed; the error gets what is left, then the output.
    let fixed = title_lines.len() + disks.len() + log_lines.len() + 4;
    let mut error = wrap_hard(&failure.error, width);
    let room = (pane.height as usize).saturating_sub(fixed).max(1);
    if error.len() > room {
        error.truncate(room);
        if let Some(last) = error.last_mut() {
            *last = format!("{}…", crate::ui::widgets::fit(last, width - 1).trim_end_matches('…'));
        }
    }
    let mut y = pane.y;
    let mut put = |lines: &[String], style: Style, y: &mut u16| {
        for line in lines {
            text(buf, pane, pane.x, *y, width, line, style);
            *y += 1;
        }
    };
    put(&title_lines, theme.bold(DANGER), &mut y);
    y += 1;
    put(&error, Style::default(), &mut y);
    y += 1;
    put(&disks, theme.fg(DIM), &mut y);
    put(&log_lines, theme.fg(DIM), &mut y);
    y += 1;
    let buttons_y = pane.y + pane.height - 1;
    let tail = Rect::new(pane.x, pane.y, pane.width, pane.height - 2);
    tail_lines(st, tail, y, buf, theme);
    let labels = [s.btn_retry, s.btn_view_log, s.btn_quit];
    let mut x = pane.x;
    for (i, label) in labels.iter().enumerate() {
        let selected = i == st.button;
        let (mark, mark_style, style) = if selected {
            ("▶ ", theme.bold(CYAN), theme.bold(CYAN))
        } else {
            ("  ", theme.fg(DIM), theme.fg(MUTED))
        };
        let used = text(buf, pane, x, buttons_y, 2, mark, mark_style);
        x += used + text(buf, pane, x + used, buttons_y, 24, label, style) + 2;
    }
}

fn draw_full_log(st: &State, body: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let width = body.width.saturating_sub(2) as usize;
    text(buf, body, body.x + 1, body.y, width, s.inst_output, theme.bold(VIOLET));
    let rows: Vec<String> = st
        .tail
        .iter()
        .flat_map(|l| {
            let mut parts = wrap_chars(l, width);
            for p in parts.iter_mut().skip(1) {
                p.insert_str(0, "  ");
            }
            parts
        })
        .collect();
    let height = body.height.saturating_sub(1) as usize;
    let end = rows.len().saturating_sub(st.scroll.min(rows.len().saturating_sub(1)));
    let start = end.saturating_sub(height);
    for (i, row) in rows[start..end].iter().enumerate() {
        text(buf, body, body.x + 1, body.y + 1 + i as u16, width, row, theme.fg(MUTED));
    }
}

/// Split at `width` columns whatever the characters are (log lines have no nice break points).
fn wrap_chars(line: &str, width: usize) -> Vec<String> {
    let width = width.saturating_sub(2).max(1);
    let mut out = vec![String::new()];
    for c in line.chars() {
        if out.last().unwrap().width() + c.width().unwrap_or(0) > width {
            out.push(String::new());
        }
        out.last_mut().unwrap().push(c);
    }
    out
}
