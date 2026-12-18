//! Flux-styled building blocks. Every widget draws straight into a `Buffer` inside the `Rect` it is
//! given and never writes outside it; every text goes through `fit` so wide or long text is truncated
//! by display width with `…`.

use super::logo::{self, LogoSize};
use super::theme::{CYAN, DIM, MUTED, RULE, SUCCESS, Theme, VIOLET, WARN};
use crate::i18n::Strings;
use crate::plan::StepId;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Height of `header`: two wordmark rows and a rule.
pub const HEADER_HEIGHT: u16 = 3;

/// Truncate `text` to at most `width` display columns, ending in `…` when it was cut.
pub fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > width - 1 {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Write `text` (fitted to `max` columns) at `(x, y)`; returns the columns used. Nothing is drawn outside `area`.
fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, max: usize, style: Style) -> u16 {
    if y < area.y || y >= area.y + area.height || x < area.x || x >= area.x + area.width {
        return 0;
    }
    let room = ((area.x + area.width - x) as usize).min(max);
    let text = fit(text, room);
    buf.set_stringn(x, y, &text, room, style);
    text.width() as u16
}

fn put_right(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) -> u16 {
    let text = fit(text, area.width as usize);
    let w = text.width() as u16;
    put(buf, area, area.x + area.width - w, y, &text, w as usize, style);
    w
}

fn fill_rule(buf: &mut Buffer, area: Rect, y: u16, x0: u16, x1: u16, theme: &Theme) {
    for x in x0..x1.min(area.x + area.width) {
        buf[(x, y)].set_char('─').set_style(theme.fg(RULE));
    }
}

/// Mini wordmark left, title and subtitle beside it, version right of the first row, simulation
/// badge right of the second, a rule under both. Needs `HEADER_HEIGHT` rows.
pub fn header(area: Rect, buf: &mut Buffer, theme: &Theme, title: &str, subtitle: &str, sim_badge: Option<&str>) {
    if area.height < HEADER_HEIGHT {
        return;
    }
    logo::render(Rect::new(area.x + 1, area.y, area.width.saturating_sub(1), 2), buf, theme, LogoSize::Small);
    let x = area.x + 1 + LogoSize::Small.width() + 3;
    let version = format!("v{} ", env!("CARGO_PKG_VERSION"));
    let vw = put_right(buf, area, area.y, &version, theme.fg(MUTED));
    let room = |used: u16| (area.x + area.width).saturating_sub(x + used + 2) as usize;
    put(buf, area, x, area.y, title, room(vw), theme.bold(MUTED));
    let badge_w = sim_badge.map(|b| put_right(buf, area, area.y + 1, &format!("{b} "), theme.fg(WARN))).unwrap_or(0);
    put(buf, area, x, area.y + 1, subtitle, room(badge_w), theme.fg(MUTED));
    fill_rule(buf, area, area.y + 2, area.x + 1, area.x + area.width - 1, theme);
}

/// `━` filled from cyan to violet, `─` in the rule colour for the rest, then the percentage.
pub fn progress_bar(area: Rect, buf: &mut Buffer, theme: &Theme, ratio: f32) {
    if area.width < 10 || area.height == 0 {
        return;
    }
    let ratio = ratio.clamp(0.0, 1.0);
    let bar = area.width.saturating_sub(7) as usize;
    let filled = (ratio * bar as f32).round() as usize;
    for i in 0..bar {
        let cell = &mut buf[(area.x + 1 + i as u16, area.y)];
        if i < filled {
            cell.set_char('━').set_style(theme.gradient_style(i as f32 / (bar - 1).max(1) as f32));
        } else {
            cell.set_char('─').set_style(theme.fg(RULE));
        }
    }
    put_right(buf, area, area.y, &format!("{:>3}% ", (ratio * 100.0).round() as u32), theme.fg(MUTED));
}

/// A 6-cell cyan→violet segment moving right over a `─` track and wrapping around: the bar of a step that has
/// no real fraction. `tick` is the animation frame.
pub fn comet_bar(area: Rect, buf: &mut Buffer, theme: &Theme, tick: usize) {
    const LEN: usize = 6;
    if area.height == 0 || area.width == 0 {
        return;
    }
    let width = area.width as usize;
    for i in 0..width {
        buf[(area.x + i as u16, area.y)].set_char('─').set_style(theme.fg(RULE));
    }
    let head = tick % (width + LEN);
    for k in 0..LEN {
        let Some(pos) = (head + k + 1).checked_sub(LEN).filter(|p| *p < width) else { continue };
        let cell = &mut buf[(area.x + pos as u16, area.y)];
        cell.set_char('━').set_style(theme.gradient_style(k as f32 / (LEN - 1) as f32));
    }
}

/// The left rail: "Steps  n/7", a rule, then one row per step. Done steps `●` (success, with their value
/// dimmed), the current one `▸` (cyan, bold), the rest `○` (dim). Row `i` is `values[i]`.
pub fn step_rail(
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
    s: &Strings,
    current: StepId,
    values: &[Option<String>; StepId::COUNT],
) {
    if area.height < 2 {
        return;
    }
    put(buf, area, area.x + 1, area.y, s.steps_title, area.width as usize, theme.bold(MUTED));
    put_right(buf, area, area.y, &format!("{}/{} ", current.index() + 1, StepId::COUNT), theme.fg(MUTED));
    fill_rule(buf, area, area.y + 1, area.x + 1, area.x + area.width - 1, theme);
    for (i, step) in StepId::ALL.iter().enumerate() {
        let y = area.y + 2 + i as u16;
        if y >= area.y + area.height {
            break;
        }
        let (mark, mark_style, name_style) = if *step == current {
            ('▸', theme.bold(CYAN), theme.bold(CYAN))
        } else if values[i].is_some() {
            ('●', theme.fg(SUCCESS), theme.fg(MUTED))
        } else {
            ('○', theme.fg(DIM), theme.fg(DIM))
        };
        buf.set_stringn(area.x + 1, y, mark.to_string(), 1, mark_style);
        let name_w = s.step_names[i].width() as u16;
        let used = put(buf, area, area.x + 4, y, s.step_names[i], area.width as usize - 4, name_style);
        if let Some(value) = &values[i] {
            let vx = area.x + 4 + name_w.max(used) + 1;
            let room = (area.x + area.width).saturating_sub(vx + 1) as usize;
            if room > 1 {
                put(buf, area, vx, y, value, room, theme.fg(DIM));
            }
        }
    }
}

/// Bottom bar: `key label` pairs (key in cyan, label muted) on the left, optional text in warn on the right.
pub fn key_bar(area: Rect, buf: &mut Buffer, theme: &Theme, keys: &[(&str, &str)], right: Option<&str>) {
    if area.height == 0 {
        return;
    }
    let right_w = right.map(|r| put_right(buf, area, area.y, &format!("{r} "), theme.fg(WARN))).unwrap_or(0);
    let limit = area.x + area.width.saturating_sub(right_w + 1);
    let mut x = area.x + 1;
    for (key, label) in keys {
        let room = limit.saturating_sub(x) as usize;
        if room < 2 {
            break;
        }
        x += put(buf, area, x, area.y, key, room, theme.bold(CYAN)) + 1;
        let room = limit.saturating_sub(x) as usize;
        x += put(buf, area, x, area.y, label, room, theme.fg(MUTED)) + 3;
    }
}

/// One row of a list: a label and an optional right-aligned tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem<'a> {
    pub label: &'a str,
    pub tag: Option<&'a str>,
}

impl<'a> ListItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, tag: None }
    }

    pub fn tag(mut self, tag: &'a str) -> Self {
        self.tag = Some(tag);
        self
    }
}

/// Draw `▌` (cursor), the marker, the label and the tag on one row, all inside `area`'s width.
struct Row<'a> {
    y: u16,
    cursor: bool,
    marker: &'a str,
    on: bool,
    label: &'a str,
    tag: Option<&'a str>,
}

fn item_row(buf: &mut Buffer, area: Rect, theme: &Theme, row: Row) {
    let Row { y, cursor, marker, on, label, tag } = row;
    let (mark_style, label_style) = match (cursor, on) {
        (true, _) => (theme.bold(CYAN), theme.bold(CYAN)),
        (false, true) => (theme.fg(SUCCESS), Style::default()),
        (false, false) => (theme.fg(DIM), theme.fg(MUTED)),
    };
    if cursor {
        buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
    }
    put(buf, area, area.x + 2, y, marker, 1, mark_style);
    let tag_w = tag.map(|t| fit(t, (area.width as usize) / 3).width() + 2).unwrap_or(0);
    let label_room = (area.width as usize).saturating_sub(5 + tag_w);
    put(buf, area, area.x + 5, y, label, label_room, label_style);
    if let Some(tag) = tag {
        let text = fit(tag, (area.width as usize) / 3);
        let w = text.width() as u16;
        put(buf, area, area.x + area.width - w - 1, y, &text, w as usize, theme.fg(DIM));
    }
}

/// Single choice: `▌ ●` on the cursor row, `○` elsewhere; the chosen item stays `●`.
#[derive(Debug, Clone)]
pub struct RadioList<'a> {
    pub items: Vec<ListItem<'a>>,
    pub cursor: usize,
    pub selected: Option<usize>,
}

impl RadioList<'_> {
    pub fn render(&self, area: Rect, buf: &mut Buffer, theme: &Theme) {
        // Keep the cursor visible by scrolling.
        let first = self.cursor.saturating_sub(area.height.saturating_sub(1) as usize);
        for (i, item) in self.items.iter().enumerate().skip(first).take(area.height as usize) {
            let y = area.y + (i - first) as u16;
            let on = self.selected == Some(i);
            item_row(
                buf,
                area,
                theme,
                Row {
                    y,
                    cursor: i == self.cursor,
                    marker: if on { "●" } else { "○" },
                    on,
                    label: item.label,
                    tag: item.tag,
                },
            );
        }
    }
}

/// A row of a `CheckList`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckRow {
    /// Section label (violet, bold) with an optional dim note after it.
    Section {
        label: String,
        note: Option<String>,
    },
    Item {
        label: String,
        tag: Option<String>,
        checked: bool,
    },
}

/// Multiple choice with section labels. `cursor` indexes `rows` (and should point at an `Item`).
#[derive(Debug, Clone)]
pub struct CheckList {
    pub rows: Vec<CheckRow>,
    pub cursor: usize,
}

impl CheckList {
    pub fn render(&self, area: Rect, buf: &mut Buffer, theme: &Theme) {
        let first = self.cursor.saturating_sub(area.height.saturating_sub(1) as usize);
        for (i, row) in self.rows.iter().enumerate().skip(first).take(area.height as usize) {
            let y = area.y + (i - first) as u16;
            match row {
                CheckRow::Section { label, note } => {
                    let used = put(
                        buf,
                        area,
                        area.x + 1,
                        y,
                        &label.to_uppercase(),
                        area.width as usize - 1,
                        theme.bold(VIOLET),
                    );
                    if let Some(note) = note {
                        let room = (area.width as usize).saturating_sub(used as usize + 4);
                        put(buf, area, area.x + 1 + used + 2, y, note, room, theme.fg(DIM));
                    }
                }
                CheckRow::Item { label, tag, checked, .. } => {
                    let marker = if *checked { "◉" } else { "○" };
                    item_row(
                        buf,
                        area,
                        theme,
                        Row { y, cursor: i == self.cursor, marker, on: *checked, label, tag: tag.as_deref() },
                    );
                }
            }
        }
    }
}

/// `⌕ query▏` on the first row with `shown de total` on the right, the filtered list below.
#[derive(Debug, Clone)]
pub struct FilterList<'a> {
    pub query: &'a str,
    pub focused: bool,
    pub shown: usize,
    pub total: usize,
    pub of_word: &'a str,
    pub list: RadioList<'a>,
}

impl FilterList<'_> {
    pub fn render(&self, area: Rect, buf: &mut Buffer, theme: &Theme) {
        if area.height == 0 {
            return;
        }
        put(buf, area, area.x + 1, area.y, "⌕", 1, theme.fg(CYAN));
        let count = format!("{} {} {} ", self.shown, self.of_word, self.total);
        let count_w = put_right(buf, area, area.y, &count, theme.fg(DIM)) as usize;
        let room = (area.width as usize).saturating_sub(count_w + 5);
        let used = put(buf, area, area.x + 3, area.y, self.query, room.saturating_sub(1), theme.bold(MUTED));
        if self.focused && room > used as usize {
            put(buf, area, area.x + 3 + used, area.y, "▏", 1, theme.fg(CYAN));
        }
        let rest = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
        self.list.render(rest, buf, theme);
    }
}

/// One-line input: `label  › value▏`; `masked` shows `•` for each character.
#[derive(Debug, Clone)]
pub struct TextInput<'a> {
    pub label: &'a str,
    pub value: &'a str,
    pub masked: bool,
    pub focused: bool,
    /// Columns reserved for the label so several inputs line up.
    pub label_width: u16,
}

impl TextInput<'_> {
    pub fn render(&self, area: Rect, buf: &mut Buffer, theme: &Theme) {
        put(buf, area, area.x + 1, area.y, self.label, self.label_width as usize, theme.fg(MUTED));
        let x = area.x + 1 + self.label_width + 2;
        put(buf, area, x, area.y, "›", 1, if self.focused { theme.bold(CYAN) } else { theme.fg(DIM) });
        let shown = if self.masked { "•".repeat(self.value.chars().count()) } else { self.value.to_string() };
        let room = (area.x + area.width).saturating_sub(x + 3) as usize;
        let used = put(buf, area, x + 2, area.y, &shown, room, theme.bold(MUTED));
        if self.focused {
            put(buf, area, x + 2 + used, area.y, "▏", 1, theme.fg(CYAN));
        }
    }
}

/// Centred "make the terminal bigger" message, drawn over everything in `area`.
pub fn too_small(area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            buf[(x, y)].reset();
        }
    }
    if area.height == 0 {
        return;
    }
    let lines = [
        (s.too_small_title.to_string(), theme.bold(WARN)),
        (s.too_small_hint.to_string(), theme.fg(MUTED)),
        (format!("{}×{}", area.width, area.height), theme.fg(DIM)),
    ];
    let top = area.y + area.height.saturating_sub(lines.len() as u16) / 2;
    for (i, (text, style)) in lines.iter().enumerate() {
        let text = fit(text, area.width as usize);
        let x = area.x + (area.width - text.width() as u16) / 2;
        put(buf, area, x, top + i as u16, &text, area.width as usize, *style);
    }
}
