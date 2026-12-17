//! Step 8: optional apps, grouped by the catalog's categories.

use super::{edit_query, filter_indices, move_cursor, text, wrap};
use crate::i18n::Strings;
use crate::plan::StepId;
use crate::ui::app::App;
use crate::ui::theme::{CYAN, MUTED, Theme};
use crate::ui::widgets::{CheckList, CheckRow};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    /// Index into the apps the filter lets through.
    pub cursor: usize,
    /// Typing goes to the query.
    pub filtering: bool,
    pub query: String,
}

/// Every app in catalog order: `(category index, app index)`.
fn all(app: &App) -> Vec<(usize, usize)> {
    app.inv.apps.categories.iter().enumerate().flat_map(|(c, cat)| (0..cat.apps.len()).map(move |a| (c, a))).collect()
}

/// The apps the query lets through, in catalog order. Matches the label and the package name.
fn visible(app: &App) -> Vec<(usize, usize)> {
    let all = all(app);
    let keep = filter_indices(&all, &app.apps.query, |&(c, a)| {
        let it = &app.inv.apps.categories[c].apps[a];
        format!("{} {}", it.label, it.name)
    });
    keep.into_iter().map(|i| all[i]).collect()
}

pub fn enter(app: &mut App) {
    app.apps = State::default();
}

/// Add or remove `name`, keeping catalog order; names the catalog no longer has stay at the end.
fn toggle(app: &mut App, name: &str) {
    let mut chosen: Vec<String> = app.draft.optional_pkgs.clone();
    if let Some(i) = chosen.iter().position(|n| n == name) {
        chosen.remove(i);
    } else {
        chosen.push(name.to_string());
    }
    let mut ordered: Vec<String> = all(app)
        .iter()
        .map(|&(c, a)| &app.inv.apps.categories[c].apps[a].name)
        .filter(|n| chosen.contains(n))
        .cloned()
        .collect();
    let extra: Vec<String> = chosen.iter().filter(|n| !ordered.contains(n)).cloned().collect();
    ordered.extend(extra);
    app.draft.optional_pkgs = ordered;
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let shown = visible(app);
    app.apps.cursor = app.apps.cursor.min(shown.len().saturating_sub(1));
    match key.code {
        KeyCode::Up | KeyCode::Down => {
            move_cursor(&mut app.apps.cursor, shown.len(), key);
        }
        KeyCode::Enter => app.next(StepId::Apps),
        KeyCode::Esc if app.apps.filtering => app.apps.filtering = false,
        KeyCode::Char('/') if !app.apps.filtering => {
            // A new search starts from nothing.
            app.apps = State { filtering: true, ..State::default() };
        }
        KeyCode::Char(' ') if !app.apps.filtering => {
            if let Some(&(c, a)) = shown.get(app.apps.cursor) {
                let name = app.inv.apps.categories[c].apps[a].name.clone();
                toggle(app, &name);
            }
        }
        _ if app.apps.filtering && edit_query(&mut app.apps.query, key) => app.apps.cursor = 0,
        _ => return false,
    }
    true
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.apps_title, Style::default().add_modifier(Modifier::BOLD));
    let sub = wrap(s.apps_sub, w);
    for (i, line) in sub.iter().enumerate() {
        text(buf, area, area.x, area.y + 1 + i as u16, w, line, theme.fg(MUTED));
    }
    let mut top = area.y + 2 + sub.len() as u16;
    let st = &app.apps;
    if st.filtering || !st.query.is_empty() {
        text(buf, area, area.x + 1, top, 1, "⌕", theme.fg(CYAN));
        let used = text(buf, area, area.x + 3, top, w - 4, &st.query, theme.bold(MUTED));
        if st.filtering {
            text(buf, area, area.x + 3 + used, top, 1, "▏", theme.fg(CYAN));
        }
        top += 1;
    }
    let count = app.draft.optional_pkgs.len();
    let count_line = Strings::with_n(if count == 1 { s.apps_selected_one } else { s.apps_selected_many }, count);
    let bottom = area.y + area.height - 1;
    text(buf, area, area.x + 1, bottom, w - 1, &count_line, theme.fg(MUTED));

    let shown = visible(app);
    if shown.is_empty() {
        text(buf, area, area.x + 3, top, w - 3, s.no_matches, theme.fg(MUTED));
        return;
    }
    let mut rows = Vec::new();
    let mut cursor_row = 0;
    let mut last_cat = usize::MAX;
    for (i, &(c, a)) in shown.iter().enumerate() {
        let cat = &app.inv.apps.categories[c];
        if c != last_cat {
            rows.push(CheckRow::Section { label: cat.label.clone(), note: None });
            last_cat = c;
        }
        let item = &cat.apps[a];
        if i == st.cursor.min(shown.len() - 1) {
            cursor_row = rows.len();
        }
        rows.push(CheckRow::Item {
            label: item.label.clone(),
            tag: item.aur.then(|| "AUR".to_string()),
            checked: app.draft.optional_pkgs.contains(&item.name),
        });
    }
    let list = Rect::new(area.x, top, area.width, bottom.saturating_sub(top));
    CheckList { rows, cursor: cursor_row }.render(list, buf, theme);
}
