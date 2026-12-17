//! The network step, between Welcome and step 1 when the machine is offline: pick a Wi-Fi network and join it.
//! The passphrase lives only here, as a `Secret`, until the connect attempt; iwd keeps it in its own profile file.

use super::{text, wrap};
use crate::engine::exec::Secret;
use crate::i18n::Strings;
use crate::live::wifi::{ConnectError, Network, Security, Station};
use crate::mode::Mode;
use crate::plan::StepId;
use crate::ui::app::{App, Outcome, Screen};
use crate::ui::theme::{CYAN, DANGER, DIM, MUTED, RULE, SUCCESS, Theme};
use crate::ui::widgets::{HEADER_HEIGHT, TextInput, header, key_bar, progress_bar};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

const CONTENT_WIDTH: u16 = 72;
const SSID_WIDTH: usize = 28;
const BARS: [&str; 4] = ["▂", "▄", "▆", "█"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// Looking for networks; the next tick scans.
    #[default]
    Scanning,
    List,
    Passphrase,
    /// The next tick connects.
    Connecting,
    NoAdapter,
    /// No live session (a development run): Wi-Fi cannot be set up.
    Unavailable,
}

#[derive(Debug)]
pub struct State {
    pub phase: Phase,
    pub station: Option<Station>,
    pub networks: Vec<Network>,
    pub cursor: usize,
    /// Held only until the connect attempt, then replaced by an empty one.
    pub passphrase: Secret,
    pub error: Option<String>,
}

impl Default for State {
    fn default() -> State {
        State {
            phase: Phase::Scanning,
            station: None,
            networks: Vec::new(),
            cursor: 0,
            passphrase: Secret::new(""),
            error: None,
        }
    }
}

/// Show the network step: scan when there is a live session, else say Wi-Fi is not available here.
pub fn enter(app: &mut App) {
    app.network =
        State { phase: if app.live.is_some() { Phase::Scanning } else { Phase::Unavailable }, ..State::default() };
    app.screen = Screen::Network;
}

/// True while the next `tick` blocks (scan or connect): the loop draws the message first.
pub fn busy(app: &App) -> bool {
    matches!(app.network.phase, Phase::Scanning | Phase::Connecting) && app.live.is_some()
}

/// Done with the network: the summary when everything is chosen already, else step 1.
fn leave(app: &mut App) {
    app.network.passphrase = Secret::new("");
    app.go(if app.draft.missing().is_empty() { StepId::Summary } else { StepId::Distro });
}

fn clear_passphrase(app: &mut App) {
    app.network.passphrase = Secret::new("");
}

fn push_char(app: &mut App, c: char) {
    let mut s = String::from(app.network.passphrase.expose());
    s.push(c);
    app.network.passphrase = Secret::new(s);
}

fn pop_char(app: &mut App) {
    let mut s = String::from(app.network.passphrase.expose());
    s.pop();
    app.network.passphrase = Secret::new(s);
}

pub fn typing(app: &App) -> bool {
    app.network.phase == Phase::Passphrase
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    match app.network.phase {
        Phase::Passphrase => handle_passphrase(app, key),
        Phase::Connecting | Phase::Scanning => {}
        Phase::List | Phase::NoAdapter | Phase::Unavailable => handle_list(app, key),
    }
    Outcome::Continue
}

fn handle_passphrase(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => push_char(app, c),
        KeyCode::Backspace => pop_char(app),
        KeyCode::Enter => {
            if crate::live::wifi::valid_passphrase(app.network.passphrase.expose()) {
                app.network.error = None;
                app.network.phase = Phase::Connecting;
            } else {
                app.network.error = Some(app.strings().net_pass_rule.to_string());
            }
        }
        KeyCode::Esc => {
            clear_passphrase(app);
            app.network.error = None;
            app.network.phase = Phase::List;
        }
        _ => {}
    }
}

fn handle_list(app: &mut App, key: KeyEvent) {
    let s = app.strings();
    let listing = app.network.phase == Phase::List;
    match key.code {
        KeyCode::Up | KeyCode::Down if listing => {
            super::move_cursor(&mut app.network.cursor, app.network.networks.len(), key);
        }
        KeyCode::Enter if listing => {
            let Some(net) = app.network.networks.get(app.network.cursor) else { return };
            match net.security {
                Security::Open => {
                    app.network.error = None;
                    app.network.phase = Phase::Connecting;
                }
                Security::Psk => {
                    clear_passphrase(app);
                    app.network.error = None;
                    app.network.phase = Phase::Passphrase;
                }
                Security::Enterprise | Security::Other => app.toast = Some(s.net_unsupported.to_string()),
            }
        }
        KeyCode::Char('r') => {
            if app.live.as_ref().is_some_and(|l| l.runner.online()) {
                app.inv.online = true;
                leave(app);
            } else if app.live.is_some() {
                app.network.error = None;
                app.network.phase = Phase::Scanning;
            }
        }
        KeyCode::Char('c') => match app.mode {
            Mode::Simulation(_) => leave(app),
            Mode::Real => app.toast = Some(s.toast_need_network.to_string()),
        },
        KeyCode::Esc => app.screen = Screen::Welcome,
        _ => {}
    }
}

/// Does the blocking work of `Scanning` and `Connecting`; true when the screen changed.
pub fn tick(app: &mut App) -> bool {
    match app.network.phase {
        Phase::Scanning => scan(app),
        Phase::Connecting => connect(app),
        _ => return false,
    }
    true
}

fn scan(app: &mut App) {
    let Some(live) = &app.live else {
        app.network.phase = Phase::Unavailable;
        return;
    };
    match live.wifi_scan() {
        Ok((Some(station), networks)) => {
            app.network.station = Some(station);
            app.network.networks = networks;
            app.network.cursor = app.network.cursor.min(app.network.networks.len().saturating_sub(1));
            app.network.phase = Phase::List;
        }
        Ok((None, _)) => app.network.phase = Phase::NoAdapter,
        Err(e) => {
            app.network.error = Some(e);
            app.network.phase = Phase::NoAdapter;
        }
    }
}

fn connect(app: &mut App) {
    let s = app.strings();
    let Some(net) = app.network.networks.get(app.network.cursor).cloned() else {
        app.network.phase = Phase::List;
        return;
    };
    let psk = net.security == Security::Psk;
    let pass = std::mem::replace(&mut app.network.passphrase, Secret::new(""));
    if matches!(app.mode, Mode::Simulation(_)) {
        app.toast = Some(s.toast_sim_no_connect.to_string());
        leave(app);
        return;
    }
    let Some(live) = &app.live else {
        app.network.phase = Phase::Unavailable;
        return;
    };
    match live.wifi_connect(&net, psk.then_some(&pass)) {
        Ok(()) => {
            app.inv.online = true;
            leave(app);
        }
        Err(e) => {
            app.network.error = Some(match &e {
                ConnectError::Failed(why) => format!("{}{why}", s.net_failed),
                ConnectError::NoInternet => s.net_no_internet.to_string(),
                ConnectError::Unsupported => s.net_unsupported.to_string(),
            });
            // Only a refused passphrase is worth retyping; "no internet" goes back to the list,
            // where `r` re-checks.
            app.network.phase =
                if psk && !matches!(e, ConnectError::NoInternet) { Phase::Passphrase } else { Phase::List };
        }
    }
}

fn security_label<'a>(net: &Network, s: &'a Strings) -> &'a str {
    match net.security {
        Security::Open => s.net_open,
        Security::Psk => "WPA",
        Security::Enterprise => "Enterprise",
        Security::Other => "—",
    }
}

fn draw_row(buf: &mut Buffer, area: Rect, y: u16, theme: &Theme, s: &Strings, net: &Network, cursor: bool) {
    let supported = matches!(net.security, Security::Open | Security::Psk);
    let (mark_style, label_style) = match (cursor, supported) {
        (true, _) => (theme.bold(CYAN), theme.bold(CYAN)),
        (false, true) => (theme.fg(DIM), Style::default()),
        (false, false) => (theme.fg(DIM), theme.fg(DIM)),
    };
    if cursor {
        buf[(area.x, y)].set_char('▌').set_style(theme.fg(CYAN));
    }
    text(buf, area, area.x + 2, y, 1, if cursor { "◉" } else { "○" }, mark_style);
    text(buf, area, area.x + 4, y, SSID_WIDTH, &net.ssid, label_style);
    let bx = area.x + 4 + SSID_WIDTH as u16 + 2;
    for (i, glyph) in BARS.iter().enumerate() {
        let style = if (i as u8) < net.bars { theme.fg(CYAN) } else { theme.fg(DIM) };
        text(buf, area, bx + i as u16, y, 1, glyph, style);
    }
    let sx = bx + BARS.len() as u16 + 2;
    let room = (area.x + area.width).saturating_sub(sx + 2) as usize;
    let mut sec = security_label(net, s).to_string();
    if !supported {
        sec = format!("{sec}  {}", s.net_unsupported);
    }
    text(buf, area, sx, y, room, &sec, theme.fg(if supported { MUTED } else { DIM }));
    if net.connected {
        text(buf, area, area.x + area.width - 2, y, 1, "✓", theme.fg(SUCCESS));
    }
}

fn draw_error(buf: &mut Buffer, area: Rect, y: u16, theme: &Theme, error: &str) {
    for (i, line) in wrap(error, area.width as usize - 2).iter().enumerate() {
        text(buf, area, area.x + 2, y + i as u16, area.width as usize - 2, line, theme.fg(DANGER));
    }
}

fn draw_content(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let st = &app.network;
    let w = area.width as usize;
    text(buf, area, area.x, area.y, w, s.net_title, Style::default().add_modifier(Modifier::BOLD));
    let sub = match st.phase {
        Phase::Passphrase | Phase::Connecting => st
            .networks
            .get(st.cursor)
            .map(|n| {
                Strings::with_n(
                    if st.phase == Phase::Connecting { s.net_connecting } else { s.net_pass_prompt },
                    &n.ssid,
                )
            })
            .unwrap_or_default(),
        Phase::Scanning => s.net_scanning.to_string(),
        Phase::NoAdapter => s.net_no_adapter.to_string(),
        Phase::Unavailable => s.net_unavailable.to_string(),
        Phase::List => s.net_sub.to_string(),
    };
    let sub_style =
        if st.phase == Phase::Connecting || st.phase == Phase::Scanning { theme.fg(CYAN) } else { theme.fg(MUTED) };
    text(buf, area, area.x, area.y + 1, w, &sub, sub_style);
    let top = area.y + 3;
    match st.phase {
        Phase::List => {
            let height = (area.y + area.height).saturating_sub(top + 3).max(1) as usize;
            if st.networks.is_empty() {
                text(buf, area, area.x + 2, top, w - 2, s.net_empty, theme.fg(DIM));
            }
            let first = st.cursor.saturating_sub(height - 1);
            for (i, net) in st.networks.iter().enumerate().skip(first).take(height) {
                let row = Rect::new(area.x, top + (i - first) as u16, area.width, 1);
                draw_row(buf, row, row.y, theme, s, net, i == st.cursor);
            }
            if let Some(e) = &st.error {
                draw_error(buf, area, top + height.min(st.networks.len().max(1)) as u16 + 1, theme, e);
            }
        }
        Phase::Passphrase => {
            let input =
                TextInput { label: "", value: st.passphrase.expose(), masked: true, focused: true, label_width: 0 };
            input.render(Rect::new(area.x + 1, top, area.width - 1, 1), buf, theme);
            buf[(area.x, top)].set_char('▌').set_style(theme.fg(CYAN));
            if let Some(e) = &st.error {
                draw_error(buf, area, top + 2, theme, e);
            }
        }
        Phase::NoAdapter => {
            if let Some(e) = &st.error {
                draw_error(buf, area, top, theme, e);
            }
        }
        Phase::Scanning | Phase::Connecting | Phase::Unavailable => {}
    }
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let subtitle = format!("◆ {}", s.net_step);
    header(Rect::new(0, 0, area.width, HEADER_HEIGHT), buf, theme, s.app_title, &subtitle, app.sim_badge());
    progress_bar(Rect::new(0, HEADER_HEIGHT, area.width, 1), buf, theme, 0.0);
    let body_y = HEADER_HEIGHT + 2;
    let body_h = area.height - body_y - 2;
    let cw = CONTENT_WIDTH.min(area.width.saturating_sub(4));
    let content = Rect::new(area.x + (area.width - cw) / 2, body_y, cw, body_h);
    draw_content(app, content, buf, theme, s);

    let simulating = matches!(app.mode, Mode::Simulation(_));
    let mut keys: Vec<(&str, &str)> = match app.network.phase {
        Phase::List => vec![("↑↓", s.key_choose), ("Enter", s.key_connect), ("r", s.key_rescan), ("Esc", s.key_back)],
        Phase::Passphrase => vec![("Enter", s.key_connect), ("Esc", s.key_back)],
        Phase::NoAdapter => vec![("r", s.key_rescan), ("Esc", s.key_back)],
        Phase::Unavailable => vec![("Esc", s.key_back)],
        Phase::Scanning | Phase::Connecting => vec![],
    };
    if simulating && !matches!(app.network.phase, Phase::Passphrase | Phase::Scanning | Phase::Connecting) {
        keys.push(("c", s.key_offline));
    }
    for x in 1..area.width - 1 {
        buf[(x, area.height - 2)].set_char('─').set_style(theme.fg(RULE));
    }
    // The header already carries the simulation badge; keeping it out of the bar leaves room for all the keys.
    let right = app.toast.as_deref();
    key_bar(Rect::new(0, area.height - 1, area.width, 1), buf, theme, &keys, right);
}
