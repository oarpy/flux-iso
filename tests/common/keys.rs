#![allow(dead_code)]

use flux_iso::ui::app::{App, Outcome};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Sends space-separated keys to the app and returns the last outcome.
/// Names: `down up left right enter esc tab space bs ctrl-c`; anything else is typed character by character.
pub fn press(app: &mut App, keys: &str) -> Outcome {
    let mut last = Outcome::Continue;
    for token in keys.split(' ').filter(|t| !t.is_empty()) {
        let named = match token {
            "down" => Some(KeyCode::Down),
            "up" => Some(KeyCode::Up),
            "left" => Some(KeyCode::Left),
            "right" => Some(KeyCode::Right),
            "enter" => Some(KeyCode::Enter),
            "esc" => Some(KeyCode::Esc),
            "tab" => Some(KeyCode::Tab),
            "space" => Some(KeyCode::Char(' ')),
            "bs" => Some(KeyCode::Backspace),
            _ => None,
        };
        if let Some(code) = named {
            last = app.handle(KeyEvent::new(code, KeyModifiers::NONE));
        } else if token == "ctrl-c" {
            last = app.handle(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        } else {
            for c in token.chars() {
                last = app.handle(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            }
        }
    }
    last
}
