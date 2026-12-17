//! Step 2: system language and console keyboard.

use super::{edit_query, filter_indices, move_cursor, text};
use crate::i18n::{self, Strings};
use crate::live::keymap::KeymapApplied;
use crate::plan::StepId;
use crate::ui::app::{App, Outcome};
use crate::ui::theme::{DIM, MUTED, Theme, VIOLET};
use crate::ui::widgets::{FilterList, ListItem, RadioList};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    Language,
    Keyboard,
}

#[derive(Debug, Default)]
pub struct State {
    pub focus: Focus,
    pub lang_query: String,
    pub lang_cursor: usize,
    pub key_query: String,
    pub key_cursor: usize,
}

const LANGUAGES: [(&str, &str); 23] = [
    ("en", "English"),
    ("es", "Español"),
    ("pt", "Português"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("ru", "Русский"),
    ("pl", "Polski"),
    ("ja", "日本語"),
    ("zh", "中文"),
    ("ko", "한국어"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("fi", "Suomi"),
    ("nb", "Norsk bokmål"),
    ("uk", "Українська"),
    ("el", "Ελληνικά"),
    ("hu", "Magyar"),
    ("ro", "Română"),
];

const COUNTRIES: [(&str, &str); 16] = [
    ("AR", "Argentina"),
    ("ES", "España"),
    ("MX", "México"),
    ("CL", "Chile"),
    ("CO", "Colombia"),
    ("UY", "Uruguay"),
    ("PE", "Perú"),
    ("VE", "Venezuela"),
    ("US", "United States"),
    ("GB", "United Kingdom"),
    ("BR", "Brasil"),
    ("PT", "Portugal"),
    ("FR", "France"),
    ("DE", "Deutschland"),
    ("IT", "Italia"),
    ("CA", "Canada"),
];

/// `es_AR.UTF-8` → `Español (Argentina)`; codes without a name stay as they are.
pub fn label(locale: &str) -> String {
    let base = locale.split('.').next().unwrap_or(locale);
    let (lang, country) = base.split_once('_').unwrap_or((base, ""));
    let Some((_, name)) = LANGUAGES.iter().find(|(c, _)| *c == lang) else { return base.to_string() };
    match COUNTRIES.iter().find(|(c, _)| *c == country) {
        Some((_, c)) => format!("{name} ({c})"),
        None if country.is_empty() => name.to_string(),
        None => format!("{name} ({country})"),
    }
}

/// The country part of `es_AR.UTF-8`.
pub fn country(locale: &str) -> Option<&str> {
    locale.split('.').next()?.split_once('_').map(|(_, c)| c.split('@').next().unwrap_or(c))
}

fn lang_matches(app: &App) -> Vec<usize> {
    filter_indices(&app.inv.locales, &app.locale.lang_query, |l| format!("{l} {}", label(l)))
}

fn key_matches(app: &App) -> Vec<usize> {
    filter_indices(&app.inv.keymaps, &app.locale.key_query, |k| k.clone())
}

pub fn enter(app: &mut App) {
    let st = &mut app.locale;
    *st = State::default();
    if let Some(i) = app.draft.locale.as_ref().and_then(|l| app.inv.locales.iter().position(|x| x == l)) {
        st.lang_cursor = i;
    }
    if let Some(i) = app.draft.keymap.as_ref().and_then(|k| app.inv.keymaps.iter().position(|x| x == k)) {
        st.key_cursor = i;
    }
}

fn pick_language(app: &mut App, matches: &[usize]) -> bool {
    let Some(&i) = matches.get(app.locale.lang_cursor) else { return false };
    let locale = app.inv.locales[i].clone();
    app.lang = i18n::lang_for(&locale);
    app.draft.locale = Some(locale);
    true
}

pub fn handle(app: &mut App, key: KeyEvent) -> bool {
    if key.code == KeyCode::Tab {
        app.locale.focus = match app.locale.focus {
            Focus::Language => Focus::Keyboard,
            Focus::Keyboard => Focus::Language,
        };
        return true;
    }
    let (lang, keys) = (lang_matches(app), key_matches(app));
    match app.locale.focus {
        Focus::Language => {
            if edit_query(&mut app.locale.lang_query, key) {
                app.locale.lang_cursor = 0;
            } else if !move_cursor(&mut app.locale.lang_cursor, lang.len(), key) {
                if key.code != KeyCode::Enter {
                    return false;
                }
                pick_language(app, &lang);
            }
        }
        Focus::Keyboard => {
            if edit_query(&mut app.locale.key_query, key) {
                app.locale.key_cursor = 0;
            } else if !move_cursor(&mut app.locale.key_cursor, keys.len(), key) {
                if key.code != KeyCode::Enter {
                    return false;
                }
                let Some(&k) = keys.get(app.locale.key_cursor) else { return true };
                // Enter here finishes the step, so make sure a language is set too.
                if app.draft.locale.is_none() && !pick_language(app, &lang) {
                    return true;
                }
                let keymap = app.inv.keymaps[k].clone();
                app.draft.keymap = Some(keymap.clone());
                apply_live_keymap(app, &keymap);
            }
        }
    }
    true
}

/// On the live ISO the keymap takes effect now; cage may have to restart for it. Then the next step.
fn apply_live_keymap(app: &mut App, keymap: &str) {
    let applied = app.live.as_ref().map(|l| l.apply_keymap(keymap, &|k| std::env::var(k).ok()));
    match applied {
        Some(KeymapApplied::Relaunch) => {
            let at = if app.return_to_summary { StepId::Summary } else { StepId::Timezone };
            // When the relaunch cannot be prepared, `relaunch` leaves the reason in the toast and we go on.
            let out = app.relaunch(at);
            if matches!(out, Outcome::Relaunch) {
                app.pending = Some(out);
                return;
            }
        }
        Some(KeymapApplied::Failed(msg)) => {
            app.toast = Some(format!("{}{msg}", app.strings().toast_keymap_failed));
        }
        _ => {}
    }
    app.next(StepId::Locale);
}

fn section(buf: &mut Buffer, area: Rect, y: u16, title: &str, theme: &Theme) {
    text(buf, area, area.x, y, area.width as usize, &title.to_uppercase(), theme.bold(VIOLET));
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.step_names[1], Style::default().add_modifier(Modifier::BOLD));
    text(buf, area, area.x, area.y + 1, w, s.locale_sub, theme.fg(MUTED));
    let st = &app.locale;
    let (lang, keys) = (lang_matches(app), key_matches(app));
    let lang_labels: Vec<String> = lang.iter().map(|&i| label(&app.inv.locales[i])).collect();
    let lang_items: Vec<ListItem> =
        lang.iter().zip(&lang_labels).map(|(&i, l)| ListItem::new(l).tag(&app.inv.locales[i])).collect();
    let key_items: Vec<ListItem> = keys.iter().map(|&i| ListItem::new(&app.inv.keymaps[i])).collect();
    // The chosen row stays marked; the focused list marks the row under the cursor like the mockups.
    let mark = |chosen: Option<usize>, cursor: usize, len: usize, focused: bool| match chosen {
        Some(i) => Some(i),
        None => (focused && cursor < len).then_some(cursor),
    };
    let chosen_lang = app.draft.locale.as_ref().and_then(|l| lang.iter().position(|&i| &app.inv.locales[i] == l));
    let chosen_key = app.draft.keymap.as_ref().and_then(|k| keys.iter().position(|&i| &app.inv.keymaps[i] == k));
    let selected_lang = mark(chosen_lang, st.lang_cursor, lang.len(), st.focus == Focus::Language);
    let selected_key = mark(chosen_key, st.key_cursor, keys.len(), st.focus == Focus::Keyboard);

    section(buf, area, area.y + 3, s.section_language, theme);
    let rows = 5u16;
    let lang_area = Rect::new(area.x, area.y + 4, area.width, rows + 1);
    FilterList {
        query: &st.lang_query,
        focused: st.focus == Focus::Language,
        shown: lang.len(),
        total: app.inv.locales.len(),
        of_word: s.of_word,
        list: RadioList { items: lang_items, cursor: st.lang_cursor, selected: selected_lang },
    }
    .render(lang_area, buf, theme);

    let ky = area.y + 4 + rows + 2;
    section(buf, area, ky, s.section_keyboard, theme);
    let key_area = Rect::new(area.x, ky + 1, area.width, rows + 1);
    FilterList {
        query: &st.key_query,
        focused: st.focus == Focus::Keyboard,
        shown: keys.len(),
        total: app.inv.keymaps.len(),
        of_word: s.of_word,
        list: RadioList { items: key_items, cursor: st.key_cursor, selected: selected_key },
    }
    .render(key_area, buf, theme);

    let ty = ky + rows + 3;
    let used = text(buf, area, area.x + 1, ty, w, s.try_label, theme.fg(MUTED));
    text(buf, area, area.x + 2 + used, ty, w, s.try_sample, theme.fg(DIM));
}
