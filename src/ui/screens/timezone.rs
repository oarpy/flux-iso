//! Step 3: time zone, proposed from the language's country.

use super::{edit_query, filter_indices, move_cursor, text};
use crate::i18n::Strings;
use crate::plan::StepId;
use crate::ui::app::App;
use crate::ui::screens::locale;
use crate::ui::theme::{DIM, MUTED, Theme};
use crate::ui::widgets::{FilterList, ListItem, RadioList};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Default)]
pub struct State {
    pub query: String,
    pub cursor: usize,
    /// The zone suggested for the chosen language.
    pub proposal: Option<String>,
}

/// First zone of the locale's country in `zone1970.tab`; `UTC` when there is none.
pub fn propose(app: &App) -> String {
    app.draft
        .locale
        .as_deref()
        .and_then(locale::country)
        .and_then(|c| app.inv.zone_by_country.get(c))
        .cloned()
        .unwrap_or_else(|| "UTC".to_string())
}

fn matches(app: &App) -> Vec<usize> {
    filter_indices(&app.inv.timezones, &app.timezone.query, |z| z.clone())
}

pub fn enter(app: &mut App) {
    let proposal = propose(app);
    let target = app.draft.timezone.clone().unwrap_or_else(|| proposal.clone());
    app.timezone = State {
        query: String::new(),
        cursor: app.inv.timezones.iter().position(|z| *z == target).unwrap_or(0),
        proposal: Some(proposal),
    };
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    let list = matches(app);
    if edit_query(&mut app.timezone.query, key) {
        app.timezone.cursor = 0;
    } else if !move_cursor(&mut app.timezone.cursor, list.len(), key) {
        if key.code != KeyCode::Enter {
            return false;
        }
        if let Some(&i) = list.get(app.timezone.cursor) {
            app.draft.timezone = Some(app.inv.timezones[i].clone());
            app.next(StepId::Timezone);
        }
    }
    true
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.step_names[2], Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.tz_sub, theme.fg(MUTED));
    let st = &app.timezone;
    let list = matches(app);
    let items: Vec<ListItem> = list
        .iter()
        .map(|&i| {
            let zone = app.inv.timezones[i].as_str();
            let item = ListItem::new(zone);
            if st.proposal.as_deref() == Some(zone) { item.tag(s.tz_suggested) } else { item }
        })
        .collect();
    let rows = area.height.saturating_sub(5).min(10);
    if list.is_empty() {
        text(buf, area, area.x + 5, area.y + 5, w - 5, s.no_matches, theme.fg(DIM));
    }
    FilterList {
        query: &st.query,
        focused: true,
        shown: list.len(),
        total: app.inv.timezones.len(),
        of_word: s.of_word,
        list: RadioList { items, cursor: st.cursor, selected: (!list.is_empty()).then_some(st.cursor) },
    }
    .render(Rect::new(area.x, area.y + 3, area.width, rows + 1), buf, theme);
}
