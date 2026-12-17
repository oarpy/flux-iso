//! The wizard state machine: which screen is up, what has been chosen, and how keys move between steps.

use super::screens::{
    self, apps, compositor, confirm, disk, disk_space, distro, done, install, locale, network, storage, summary,
    timezone, user,
};
use super::theme::{RULE, Theme};
use super::widgets::{HEADER_HEIGHT, header, key_bar, progress_bar, step_rail, too_small};
use crate::engine::Progress;
use crate::i18n::{self, Lang, Strings};
use crate::live::{Live, RESUME_FILE, Resume};
use crate::mode::Mode;
use crate::plan::{Draft, Plan, SecretsInput, StepId};
use crate::probe::Inventory;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::time::Duration;

pub const MIN_WIDTH: u16 = 80;
pub const MIN_HEIGHT: u16 = 24;
const RAIL_WIDTH: u16 = 34;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    /// Wi-Fi, when the machine is offline.
    Network,
    /// "Quit?" over the screen that asked.
    Leave(Box<Screen>),
    Step(StepId),
    /// Built in the disk task.
    DiskSpace,
    /// Built in the summary task.
    ConfirmErase,
    /// The engine is running.
    Installing,
    /// A step failed.
    Failed,
    /// The install finished.
    Done,
}

impl Screen {
    /// A stable name for the marker file: `welcome`, `leave`, `step-<step>`, `disk-space`, ...
    pub fn slug(&self) -> String {
        match self {
            Screen::Welcome => "welcome".into(),
            Screen::Network => "network".into(),
            Screen::Leave(_) => "leave".into(),
            Screen::Step(step) => format!(
                "step-{}",
                match step {
                    StepId::Distro => "distro",
                    StepId::Locale => "locale",
                    StepId::Timezone => "timezone",
                    StepId::Disk => "disk",
                    StepId::Storage => "storage",
                    StepId::User => "user",
                    StepId::Compositor => "compositor",
                    StepId::Apps => "apps",
                    StepId::Summary => "summary",
                }
            ),
            Screen::DiskSpace => "disk-space".into(),
            Screen::ConfirmErase => "confirm-erase".into(),
            Screen::Installing => "installing".into(),
            Screen::Failed => "failed".into(),
            Screen::Done => "done".into(),
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    Continue,
    Quit,
    Install(Plan, SecretsInput),
    Export(Plan),
    /// Start the install again from step 1.
    Retry,
    /// Restart the machine.
    Reboot,
    /// Exit 75: the launcher starts the installer again, from the resume file.
    Relaunch,
}

pub struct App {
    pub screen: Screen,
    pub draft: Draft,
    pub secrets: SecretsInput,
    pub inv: Inventory,
    pub mode: Mode,
    pub lang: Lang,
    pub return_to_summary: bool,
    pub toast: Option<String>,
    pub export_to: Option<PathBuf>,
    pub theme: Theme,
    pub distro: distro::State,
    pub network: network::State,
    pub locale: locale::State,
    pub timezone: timezone::State,
    pub disk: disk::State,
    pub disk_space: disk_space::State,
    pub storage: storage::State,
    pub user: user::State,
    pub compositor: compositor::State,
    pub apps: apps::State,
    pub summary: summary::State,
    pub confirm: confirm::State,
    pub install: install::State,
    /// Set by `--experimental-install`; lets `run.rs` build a real executor.
    pub allow_real_install: bool,
    /// An install failed in this run and none finished since: quitting is exit 4 even after Retry.
    pub install_failed: bool,
    /// Every PARTUUID the engine erased in this session; handed to the next run so a Retry still removes the
    /// erased system's firmware entries.
    pub erased_partuuids: Vec<String>,
    /// Set by `--live`: the side effects of the live ISO session.
    pub live: Option<Live>,
    /// An outcome a step handler asked for; the next `handle` on a step screen returns it.
    pub pending: Option<Outcome>,
}

impl App {
    /// A loaded plan starts at the summary; otherwise the welcome screen.
    pub fn new(inv: Inventory, mode: Mode, lang: Lang, loaded: Option<Plan>, export_to: Option<PathBuf>) -> App {
        let mut app = App {
            screen: Screen::Welcome,
            draft: Draft::default(),
            secrets: SecretsInput::default(),
            inv,
            mode,
            lang,
            return_to_summary: false,
            toast: None,
            export_to,
            theme: Theme::from_env(),
            distro: distro::State::default(),
            network: network::State::default(),
            locale: locale::State::default(),
            timezone: timezone::State::default(),
            disk: disk::State::default(),
            disk_space: disk_space::State::default(),
            storage: storage::State::default(),
            user: user::State::default(),
            compositor: compositor::State::default(),
            apps: apps::State::default(),
            summary: summary::State::default(),
            confirm: confirm::State::default(),
            install: install::State::default(),
            allow_real_install: false,
            install_failed: false,
            erased_partuuids: Vec::new(),
            live: None,
            pending: None,
        };
        if let Some(plan) = loaded {
            app.lang = i18n::lang_for(&plan.locale);
            app.draft = Draft::from(plan);
            // A real install needs UEFI and internet: let the Welcome screen block it or ask for a network
            // instead of skipping to the summary.
            if !(mode == Mode::Real && (!app.inv.uefi || !app.inv.online)) {
                app.screen = Screen::Step(StepId::Summary);
            }
        }
        app
    }

    pub fn with_live(mut self, live: Live) -> App {
        self.live = Some(live);
        self
    }

    /// Continue where a relaunch left off. Secrets are never in the file: when some were typed, say so.
    pub fn resume(&mut self, r: Resume) {
        self.draft = r.draft;
        if let Some(locale) = &self.draft.locale {
            self.lang = i18n::lang_for(locale);
        }
        self.return_to_summary = r.return_to_summary;
        self.go(r.at);
        // `go(Summary)` clears the flag; a resumed edit from the summary keeps it for every other step.
        self.return_to_summary = r.return_to_summary && r.at != StepId::Summary;
        if r.secrets_lost {
            self.toast = Some(self.strings().toast_keyboard_retype.to_string());
        }
    }

    /// Save the wizard to the resume file and ask the launcher to start again. Without a live session, or when
    /// the file cannot be written, the wizard goes on with a toast.
    pub fn relaunch(&mut self, at: StepId) -> Outcome {
        let s = self.strings();
        let Some(live) = &self.live else { return Outcome::Continue };
        let x = &self.secrets;
        let lost = [&x.password, &x.password_again, &x.passphrase, &x.passphrase_again].iter().any(|t| !t.is_empty());
        let resume = Resume::new(self.draft.clone(), at, self.return_to_summary, lost);
        match resume.save(&live.run_dir.join(RESUME_FILE)) {
            Ok(()) => Outcome::Relaunch,
            Err(e) => {
                self.toast = Some(Strings::with_n(s.toast_relaunch_failed, e));
                Outcome::Continue
            }
        }
    }

    pub fn strings(&self) -> &'static Strings {
        i18n::strings(self.lang)
    }

    /// The simulation badge, when this run cannot change the system.
    pub fn sim_badge(&self) -> Option<&'static str> {
        matches!(self.mode, Mode::Simulation(_)).then(|| self.strings().sim_badge)
    }

    /// Show `step`, filling its screen state from what is already chosen.
    pub fn go(&mut self, step: StepId) {
        match step {
            StepId::Distro => distro::enter(self),
            StepId::Locale => locale::enter(self),
            StepId::Timezone => timezone::enter(self),
            StepId::Disk => disk::enter(self),
            StepId::Storage => storage::enter(self),
            StepId::User => user::enter(self),
            StepId::Compositor => compositor::enter(self),
            StepId::Apps => apps::enter(self),
            StepId::Summary => {
                // Every way into the summary ends a walk that started from it.
                self.return_to_summary = false;
            }
        }
        self.screen = Screen::Step(step);
    }

    /// Enter on a valid choice: the next step, or back to the summary when editing from it.
    pub fn next(&mut self, from: StepId) {
        let to = if self.return_to_summary { StepId::Summary } else { StepId::ALL[(from.index() + 1).min(8)] };
        self.go(to);
    }

    /// Esc: the step before; Esc on the first step asks to quit.
    pub fn back(&mut self, from: StepId) {
        if self.return_to_summary {
            self.go(StepId::Summary);
        } else if from == StepId::Distro {
            self.screen = Screen::Leave(Box::new(Screen::Step(from)));
        } else {
            self.go(StepId::ALL[from.index().saturating_sub(1)]);
        }
    }

    /// Tab: the summary once every required step has a value, else a toast.
    pub fn jump_to_summary(&mut self) {
        if self.draft.missing().is_empty() {
            self.go(StepId::Summary);
        } else {
            self.toast = Some(self.strings().toast_incomplete.to_string());
        }
    }

    /// Show the install screen from step 1, with a fresh state.
    pub fn begin_install(&mut self, log_path: Option<PathBuf>) {
        self.install = install::State::new(log_path);
        self.toast = None;
        self.screen = Screen::Installing;
    }

    /// An engine event; works whatever the terminal size, so the screen is right when it grows back.
    pub fn on_progress(&mut self, p: Progress) {
        match p {
            Progress::Failed(_) => self.install_failed = true,
            Progress::Done(_) => self.install_failed = false,
            Progress::Erased(ref ids) => {
                for id in ids {
                    if !self.erased_partuuids.contains(id) {
                        self.erased_partuuids.push(id.clone());
                    }
                }
            }
            _ => {}
        }
        if let Some(screen) = install::apply(&mut self.install, p) {
            self.screen = screen;
        }
    }

    /// Time since the install began: the header clock and the animations.
    /// Returns whether the app changed the screen on its own and wants it drawn again before reading a key.
    pub fn tick(&mut self, elapsed: Duration) -> bool {
        if self.screen == Screen::Installing {
            self.install.elapsed = elapsed;
        }
        if self.screen == Screen::Network {
            return network::tick(self);
        }
        false
    }

    /// The next `tick` blocks (a Wi-Fi scan or connect): draw the screen before calling it.
    pub fn busy(&self) -> bool {
        self.screen == Screen::Network && network::busy(self)
    }

    pub fn handle(&mut self, key: KeyEvent) -> Outcome {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            if self.screen == Screen::Installing {
                // The engine cannot be interrupted halfway.
                self.toast = Some(self.strings().toast_no_interrupt.to_string());
                return Outcome::Continue;
            }
            return Outcome::Quit;
        }
        self.toast = None;
        match self.screen.clone() {
            Screen::Welcome => screens::welcome::handle(self, key),
            Screen::Network => network::handle(self, key),
            Screen::Leave(_) => screens::leave::handle(self, key),
            Screen::Step(StepId::Summary) => summary::handle(self, key),
            Screen::Step(step) => {
                let handled = match step {
                    StepId::Distro => distro::handle(self, key),
                    StepId::Locale => locale::handle(self, key),
                    StepId::Timezone => timezone::handle(self, key),
                    StepId::Disk => disk::handle(self, key),
                    StepId::Storage => storage::handle(self, key),
                    StepId::User => user::handle(self, key),
                    StepId::Compositor => compositor::handle(self, key),
                    StepId::Apps => apps::handle(self, key),
                    _ => false,
                };
                if !handled {
                    match key.code {
                        KeyCode::Esc => self.back(step),
                        KeyCode::Tab => self.jump_to_summary(),
                        _ => {}
                    }
                }
                self.pending.take().unwrap_or(Outcome::Continue)
            }
            Screen::DiskSpace => {
                disk_space::handle(self, key);
                Outcome::Continue
            }
            Screen::ConfirmErase => confirm::handle(self, key),
            Screen::Installing | Screen::Failed => install::handle(self, key),
            Screen::Done => done::handle(self, key),
        }
    }

    /// Whether typed or pasted text would land in an input on the current screen.
    pub fn typing(&self) -> bool {
        match &self.screen {
            Screen::ConfirmErase => true,
            Screen::Network => network::typing(self),
            Screen::DiskSpace => disk_space::typing(self),
            Screen::Step(StepId::User | StepId::Timezone | StepId::Locale) => true,
            Screen::Step(StepId::Storage) => storage::typing(self),
            Screen::Step(StepId::Apps) => self.apps.filtering,
            _ => false,
        }
    }

    /// Bracketed paste: the text goes into the focused input as typed characters, with line breaks and other
    /// control characters dropped, so a pasted line can never act as Enter.
    pub fn paste(&mut self, pasted: &str) {
        if !self.typing() {
            return;
        }
        for c in pasted.chars().filter(|c| !c.is_control()) {
            self.handle(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let theme = self.theme;
        let s = self.strings();
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            too_small(area, f.buffer_mut(), &theme, s);
            return;
        }
        let buf = f.buffer_mut();
        self.draw_screen(&self.screen, area, buf, &theme, s);
    }

    fn draw_screen(&self, screen: &Screen, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
        match screen {
            Screen::Welcome => screens::welcome::draw(self, area, buf, theme, s),
            Screen::Network => network::draw(self, area, buf, theme, s),
            Screen::Leave(inner) => {
                self.draw_screen(inner, area, buf, theme, s);
                screens::leave::draw(area, buf, theme, s);
            }
            Screen::Step(step) => self.draw_step(*step, area, buf, theme, s),
            Screen::DiskSpace => self.draw_step(StepId::Disk, area, buf, theme, s),
            Screen::ConfirmErase => self.draw_confirm(area, buf, theme, s),
            Screen::Installing | Screen::Failed => install::draw(self, area, buf, theme, s),
            Screen::Done => done::draw(self, area, buf, theme, s),
        }
    }

    /// Per-step values shown in the rail beside the done steps.
    fn rail_values(&self) -> [Option<String>; 9] {
        let d = &self.draft;
        let mut v: [Option<String>; 9] = Default::default();
        v[0] = d.distro.map(|x| x.label().to_string());
        v[1] = d
            .locale
            .as_ref()
            .zip(d.keymap.as_ref())
            .map(|(l, k)| format!("{} · {k}", l.split('.').next().unwrap_or(l)));
        v[2] = d.timezone.clone();
        v[3] = d.system_disk.as_ref().map(|id| {
            self.inv.disks.iter().find(|x| &x.id == id).map(|x| x.model.clone()).unwrap_or_else(|| id.0.clone())
        });
        v[4] = d.system_disk.as_ref().map(|_| {
            if d.encrypt { format!("{} · LUKS", d.filesystem.label()) } else { d.filesystem.label().to_string() }
        });
        v[5] = d.username.clone();
        v[6] = d.compositor.map(|c| c.label().to_string());
        v[7] = (!d.optional_pkgs.is_empty()).then(|| {
            let n = d.optional_pkgs.len();
            Strings::with_n(
                if n == 1 { self.strings().apps_selected_one } else { self.strings().apps_selected_many },
                n,
            )
        });
        v
    }

    fn draw_step(&self, step: StepId, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
        let distro = self.draft.distro.map(|d| d.label()).unwrap_or("—");
        let subtitle = format!("◆ {distro}  ·  {}", s.step_of(step.index() + 1, 9));
        header(Rect::new(0, 0, area.width, HEADER_HEIGHT), buf, theme, s.app_title, &subtitle, self.sim_badge());
        progress_bar(Rect::new(0, HEADER_HEIGHT, area.width, 1), buf, theme, step.index() as f32 / 9.0);
        let body_y = HEADER_HEIGHT + 2;
        let body_h = area.height - body_y - 2;
        step_rail(Rect::new(0, body_y, RAIL_WIDTH, body_h), buf, theme, s, step, &self.rail_values());
        for y in body_y..body_y + body_h {
            buf[(RAIL_WIDTH, y)].set_char('│').set_style(theme.fg(RULE));
        }
        let content = Rect::new(RAIL_WIDTH + 2, body_y, area.width - RAIL_WIDTH - 4, body_h);
        let keys: Vec<(&str, &str)> = match step {
            StepId::Distro => {
                vec![("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back), ("Tab", s.key_summary)]
            }
            StepId::Locale => {
                vec![("Tab", s.key_lang_kb), ("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back)]
            }
            StepId::Timezone => {
                vec![(s.key_type, s.key_search), ("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back)]
            }
            StepId::Disk if self.screen == Screen::DiskSpace => {
                vec![(s.key_space, s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back)]
            }
            StepId::Disk => {
                vec![("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back), ("Tab", s.key_summary)]
            }
            StepId::Storage => {
                vec![(s.key_space, s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back)]
            }
            StepId::User => vec![("Tab", s.key_next_field), ("Enter", s.key_next), ("Esc", s.key_back)],
            StepId::Compositor => {
                vec![("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back), ("Tab", s.key_summary)]
            }
            StepId::Apps if self.apps.filtering => {
                vec![("↑↓", s.key_move), (s.key_type, s.key_filter), ("Enter", s.key_next), ("Esc", s.key_done)]
            }
            StepId::Apps => vec![
                ("↑↓", s.key_move),
                (s.key_space, s.key_toggle),
                ("/", s.key_search),
                ("Enter", s.key_next),
                ("Esc", s.key_back),
            ],
            StepId::Summary if self.summary.buttons => {
                vec![("←→", s.key_switch), ("Enter", s.key_accept), ("Tab", s.key_list), ("s", s.key_save_plan)]
            }
            StepId::Summary => {
                vec![("↑↓", s.key_move), ("Enter", s.key_edit), ("Tab", s.key_buttons), ("s", s.key_save_plan)]
            }
        };
        match step {
            StepId::Distro => distro::draw(self, content, buf, theme, s),
            StepId::Locale => locale::draw(self, content, buf, theme, s),
            StepId::Timezone => timezone::draw(self, content, buf, theme, s),
            StepId::Disk if self.screen == Screen::DiskSpace => disk_space::draw(self, content, buf, theme, s),
            StepId::Disk => disk::draw(self, content, buf, theme, s),
            StepId::Storage => storage::draw(self, content, buf, theme, s),
            StepId::User => user::draw(self, content, buf, theme, s),
            StepId::Compositor => compositor::draw(self, content, buf, theme, s),
            StepId::Apps => apps::draw(self, content, buf, theme, s),
            StepId::Summary => summary::draw(self, content, buf, theme, s),
        }
        let bar = Rect::new(0, area.height - 1, area.width, 1);
        let right = self.toast.as_deref().or(self.sim_badge());
        for x in 1..area.width - 1 {
            buf[(x, area.height - 2)].set_char('─').set_style(theme.fg(RULE));
        }
        key_bar(bar, buf, theme, &keys, right);
    }

    fn draw_confirm(&self, area: Rect, buf: &mut Buffer, theme: &Theme, s: &Strings) {
        let distro = self.draft.distro.map(|d| d.label()).unwrap_or("—");
        let subtitle = format!("◆ {distro}  ·  {}", s.confirm_step);
        header(Rect::new(0, 0, area.width, HEADER_HEIGHT), buf, theme, s.app_title, &subtitle, self.sim_badge());
        progress_bar(Rect::new(0, HEADER_HEIGHT, area.width, 1), buf, theme, 1.0);
        let body_y = HEADER_HEIGHT + 2;
        confirm::draw(self, Rect::new(0, body_y, area.width, area.height - body_y - 2), buf, theme, s);
        for x in 1..area.width - 1 {
            buf[(x, area.height - 2)].set_char('─').set_style(theme.fg(RULE));
        }
        let keys = [("Enter", s.key_install), ("Esc", s.key_back_summary)];
        let right = self.toast.as_deref().or(self.sim_badge());
        key_bar(Rect::new(0, area.height - 1, area.width, 1), buf, theme, &keys, right);
    }
}
