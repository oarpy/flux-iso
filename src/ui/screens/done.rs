//! The end: a card with what was installed, and the choice between installing Flux now, restarting and the
//! terminal.

use super::install::{Chrome, FluxNow, chrome, mmss, wrap_hard};
use super::text;
use crate::i18n::Strings;
use crate::ui::app::{App, Outcome};
use crate::ui::theme::{CYAN, DIM, MUTED, RULE, SUCCESS, Theme, WARN};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};

const CARD_WIDTH: u16 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Flux,
    Reboot,
    Terminal,
}

/// "Install Flux now" until Flux is installed.
pub fn buttons(app: &App) -> &'static [Button] {
    match app.install.flux {
        FluxNow::Installed => &[Button::Reboot, Button::Terminal],
        FluxNow::Later | FluxNow::Missing => &[Button::Flux, Button::Reboot, Button::Terminal],
    }
}

pub fn handle(app: &mut App, key: KeyEvent) -> Outcome {
    let btns = buttons(app);
    let st = &mut app.install;
    if st.confirm_reboot {
        match key.code {
            KeyCode::Enter => return Outcome::Reboot,
            KeyCode::Esc => st.confirm_reboot = false,
            _ => {}
        }
        return Outcome::Continue;
    }
    match key.code {
        KeyCode::Left => st.button = st.button.saturating_sub(1),
        KeyCode::Right => st.button = (st.button + 1).min(btns.len() - 1),
        KeyCode::Enter => match btns[st.button.min(btns.len() - 1)] {
            Button::Flux => return Outcome::InstallFlux,
            Button::Reboot => st.confirm_reboot = true,
            Button::Terminal => return Outcome::Quit,
        },
        _ => {}
    }
    Outcome::Continue
}

pub fn draw(app: &App, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let st = &app.install;
    let sim = app.sim_badge().is_some();
    let distro = app.draft.distro.map(|d| d.label()).unwrap_or("—");
    let total = st.total.unwrap_or_default();
    let keys = [("←→", s.key_switch), ("Enter", s.key_accept)];
    let body = chrome(
        app,
        area,
        buf,
        theme,
        &Chrome { title: s.app_title, clock: total, ratio: 1.0, keys: &keys, log_path: false },
    );

    let disk = app
        .draft
        .system_disk
        .as_ref()
        .map(|id| app.inv.disks.iter().find(|d| &d.id == id).map(|d| d.model.clone()).unwrap_or_else(|| id.0.clone()))
        .unwrap_or_default();
    let rows = [
        (s.done_time, mmss(total)),
        (s.sum_labels[0], distro.to_string()),
        (s.sum_labels[3], disk),
        (s.sum_labels[6], app.draft.username.clone().unwrap_or_default()),
    ];
    let w = CARD_WIDTH.min(area.width.saturating_sub(4));
    let card_h = rows.len() as u16 + 6;
    let flux_line = match st.flux {
        FluxNow::Later => s.done_flux_later,
        FluxNow::Installed => s.done_flux_ok,
        FluxNow::Missing => s.done_flux_missing,
    };
    let notes: Vec<(String, Style)> = wrap_hard(flux_line, w as usize - 2)
        .into_iter()
        .map(|l| (l, theme.fg(if st.flux == FluxNow::Missing { WARN } else { MUTED })))
        .chain(wrap_hard(s.done_usb, w as usize - 2).into_iter().map(|l| (l, theme.fg(DIM))))
        .collect();
    let used = card_h + notes.len() as u16 + 3;
    let top = body.y + body.height.saturating_sub(used) / 2;
    let x = (area.width - w) / 2;
    let card = Rect::new(x, top, w, card_h.min(body.height));
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(theme.fg(SUCCESS));
    let inner = block.inner(card);
    if !st.confirm_reboot {
        block.render(card, buf);
    }
    let iw = inner.width as usize - 4;
    let title = if sim { s.done_title_sim } else { s.done_title };
    if !st.confirm_reboot {
        text(buf, inner, inner.x + 2, inner.y + 1, iw, &format!("✓ {title}"), theme.bold(SUCCESS));
    }
    for (i, (label, value)) in rows.iter().enumerate().filter(|_| !st.confirm_reboot) {
        let y = inner.y + 3 + i as u16;
        text(buf, inner, inner.x + 2, y, 16, label, theme.fg(MUTED));
        text(buf, inner, inner.x + 20, y, iw.saturating_sub(18), value, Style::default());
    }
    let mut y = card.y + card_h + 1;
    for (line, style) in &notes {
        text(buf, body, x + 1, y, w as usize - 2, line, *style);
        y += 1;
    }
    y += 1;
    let mut bx = x + 1;
    let labels = buttons(app).iter().map(|b| match b {
        Button::Flux => s.btn_flux,
        Button::Reboot => s.btn_reboot,
        Button::Terminal => s.btn_terminal,
    });
    for (i, label) in labels.enumerate() {
        let (mark, mark_style, style) = if i == st.button {
            ("▶ ", theme.bold(CYAN), theme.bold(CYAN))
        } else {
            ("  ", theme.fg(DIM), theme.fg(MUTED))
        };
        let used = text(buf, body, bx, y, 2, mark, mark_style);
        bx += used + text(buf, body, bx + used, y, 30, label, style) + 2;
    }
    if st.confirm_reboot {
        draw_confirm(card, buf, theme, s);
    }
}

/// Over the card's place, which is left empty while it is up.
fn draw_confirm(area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
    let w = area.width;
    let lines = wrap_hard(s.reboot_confirm, w as usize - 6);
    let h = (lines.len() as u16 + 6).min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    Clear.render(r, buf);
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(theme.fg(RULE));
    let inner = block.inner(r);
    block.render(r, buf);
    let mut y = inner.y + 1;
    for line in &lines {
        text(buf, inner, inner.x + 2, y, inner.width as usize - 4, line, theme.bold(WARN));
        y += 1;
    }
    y += 1;
    let used = text(buf, inner, inner.x + 2, y, 5, "Enter", theme.bold(CYAN)) + 1;
    let used = used + text(buf, inner, inner.x + 2 + used, y, 14, s.btn_reboot, theme.fg(MUTED)) + 3;
    let used = used + text(buf, inner, inner.x + 2 + used, y, 3, "Esc", theme.bold(CYAN)) + 1;
    text(buf, inner, inner.x + 2 + used, y, 14, s.key_back, theme.fg(MUTED));
}
