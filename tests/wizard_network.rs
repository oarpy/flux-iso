mod common;

use common::keys::press;
use common::render::render_to_string;
use common::{RecordingRunner, fixture_inventory, fixture_plan};
use flux_iso::i18n::{self, Lang};
use flux_iso::live::wifi;
use flux_iso::live::{Live, Session};
use flux_iso::mode::{Mode, SimReason};
use flux_iso::plan::StepId;
use flux_iso::ui::app::{App, Screen};
use flux_iso::ui::screens::network::Phase;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const OBJECTS: &str = include_str!("fixtures/iwd/objects.json");
const NO_STATION: &str = include_str!("fixtures/iwd/objects-no-station.json");
const ORDERED: &str = include_str!("fixtures/iwd/ordered.json");
const STATION: &str = "/net/connman/iwd/0/4";
const CASA: &str = "/net/connman/iwd/0/4/0_x";
const CAFE_LIBRE: &str = "/net/connman/iwd/0/4/2_x";
const SIM: Mode = Mode::Simulation(SimReason::DryRunFlag);

fn key(args: &[&str]) -> String {
    format!("busctl {}", args.join(" "))
}

struct Rig {
    app: App,
    calls: Rc<RefCell<Vec<String>>>,
    online: Rc<std::cell::Cell<bool>>,
}

fn rig(dir: &Path, mode: Mode, lang: Lang, objects: &str, fail_connect: bool) -> Rig {
    rig_ex(dir, mode, lang, objects, fail_connect, true)
}

fn rig_ex(dir: &Path, mode: Mode, lang: Lang, objects: &str, fail_connect: bool, online_on_connect: bool) -> Rig {
    let mut rec = RecordingRunner {
        outputs: HashMap::from([
            (key(&wifi::objects_args()), vec![objects.to_string()]),
            (key(&wifi::ordered_args(STATION)), vec![ORDERED.to_string()]),
        ]),
        ..Default::default()
    };
    // Any successful Connect brings the machine online.
    rec.online_after = online_on_connect.then(|| key(&wifi::connect_args("")[..3]));
    if fail_connect {
        rec.failures.insert(key(&wifi::connect_args(CASA)), "Call failed: Operation failed\n".into());
    }
    let calls = rec.calls.clone();
    let online = rec.online.clone();
    let mut live = Live::new(Session::Cage, dir.to_path_buf(), dir.join("run"), Box::new(rec));
    live.pause = |_: Duration| {};
    let mut inv = fixture_inventory();
    inv.online = false;
    let app = App::new(inv, mode, lang, None, None).with_live(live);
    Rig { app, calls, online }
}

fn render(app: &mut App, w: u16, h: u16) -> String {
    render_to_string(|f| app.draw(f), w, h)
}

fn at_list(r: &mut Rig) {
    press(&mut r.app, "enter");
    assert_eq!(r.app.screen, Screen::Network);
    assert_eq!(r.app.network.phase, Phase::Scanning);
    r.app.tick(Duration::ZERO);
    assert_eq!(r.app.network.phase, Phase::List);
}

fn ssids(app: &App) -> Vec<&str> {
    app.network.networks.iter().map(|n| n.ssid.as_str()).collect()
}

#[test]
fn online_machines_skip_the_network_step() {
    let mut a = App::new(fixture_inventory(), SIM, Lang::Es, None, None);
    press(&mut a, "enter");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
}

#[test]
fn offline_welcome_scans_and_lists_in_iwd_order() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    assert_eq!(ssids(&r.app), ["Casa", "Café 5G", "Cafe Libre", "Uni"]);
    assert_eq!(Screen::Network.slug(), "network");
}

#[test]
fn a_wrong_length_passphrase_is_refused_then_a_good_one_connects_in_real_mode() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), Mode::Real, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "enter");
    assert_eq!(r.app.network.phase, Phase::Passphrase);
    assert!(r.app.typing());
    press(&mut r.app, "corta enter");
    let s = i18n::strings(Lang::Es);
    assert_eq!(r.app.network.error.as_deref(), Some(s.net_pass_rule));
    assert_eq!(r.app.network.phase, Phase::Passphrase);
    assert!(r.calls.borrow().iter().all(|c| !c.contains("Connect")));
    press(&mut r.app, "bs bs bs bs bs hunter22 enter");
    assert_eq!(r.app.network.phase, Phase::Connecting);
    let out = render(&mut r.app, 100, 30);
    assert!(out.contains("Conectando a Casa…"), "{out}");
    insta::assert_snapshot!("connecting_es_100x30", out);

    assert!(r.app.tick(Duration::ZERO));
    assert_eq!(r.app.screen, Screen::Step(StepId::Distro));
    assert!(r.app.inv.online);
    assert!(r.app.network.passphrase.expose().is_empty());
    let file = t.path().join("var/lib/iwd/Casa.psk");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "[Security]\nPassphrase=hunter22\n");
    let calls = r.calls.borrow();
    assert!(calls.iter().all(|c| !c.contains("hunter22")), "{calls:?}");
    assert!(calls.contains(&key(&wifi::connect_args(CASA))));
}

#[test]
fn a_refused_connection_returns_to_the_passphrase_empty_with_the_reason() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), Mode::Real, Lang::Es, OBJECTS, true);
    at_list(&mut r);
    press(&mut r.app, "enter wrongpass1 enter");
    assert!(r.app.tick(Duration::ZERO));
    assert_eq!(r.app.network.phase, Phase::Passphrase);
    assert!(r.app.network.passphrase.expose().is_empty());
    assert_eq!(r.app.network.error.as_deref(), Some("No se pudo conectar: Operation failed"));
    assert!(!t.path().join("var/lib/iwd/Casa.psk").exists());
    assert!(!r.app.inv.online);
    let out = render(&mut r.app, 100, 30);
    assert!(out.contains("No se pudo conectar: Operation failed"), "{out}");
}

#[test]
fn no_internet_after_a_psk_connect_goes_back_to_the_list() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig_ex(t.path(), Mode::Real, Lang::Es, OBJECTS, false, false);
    at_list(&mut r);
    press(&mut r.app, "enter hunter22 enter");
    assert!(r.app.tick(Duration::ZERO));
    assert_eq!(r.app.screen, Screen::Network);
    assert_eq!(r.app.network.phase, Phase::List);
    assert_eq!(r.app.network.error.as_deref(), Some(i18n::strings(Lang::Es).net_no_internet));
    assert!(r.app.network.passphrase.expose().is_empty());
    assert!(!r.app.inv.online);
}

#[test]
fn an_open_network_connects_without_a_passphrase_or_a_profile() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), Mode::Real, Lang::En, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "down down enter");
    assert_eq!(r.app.network.phase, Phase::Connecting);
    assert!(r.app.tick(Duration::ZERO));
    assert_eq!(r.app.screen, Screen::Step(StepId::Distro));
    assert!(r.app.inv.online);
    assert!(r.calls.borrow().contains(&key(&wifi::connect_args(CAFE_LIBRE))));
    assert!(!t.path().join("var/lib/iwd").exists());
}

#[test]
fn simulation_walks_the_same_path_without_touching_anything() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "enter hunter22 enter");
    assert_eq!(r.app.network.phase, Phase::Connecting);
    r.app.tick(Duration::ZERO);
    assert_eq!(r.app.screen, Screen::Step(StepId::Distro));
    assert_eq!(r.app.toast.as_deref(), Some(i18n::strings(Lang::Es).toast_sim_no_connect));
    assert!(!t.path().join("var").exists());
    assert!(r.calls.borrow().iter().all(|c| !c.contains("Connect")));
    assert!(r.app.network.passphrase.expose().is_empty());
}

#[test]
fn c_continues_offline_only_in_simulation() {
    let t = tempfile::tempdir().unwrap();
    let mut sim = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut sim);
    press(&mut sim.app, "c");
    assert_eq!(sim.app.screen, Screen::Step(StepId::Distro));

    let mut real = rig(t.path(), Mode::Real, Lang::Es, OBJECTS, false);
    at_list(&mut real);
    press(&mut real.app, "c");
    assert_eq!(real.app.screen, Screen::Network);
    assert_eq!(real.app.toast.as_deref(), Some(i18n::strings(Lang::Es).toast_need_network));
}

#[test]
fn enterprise_networks_are_not_supported() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::En, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "down down down enter");
    assert_eq!(r.app.toast.as_deref(), Some("not supported"));
    assert_eq!(r.app.network.phase, Phase::List);
}

#[test]
fn no_wifi_adapter_then_a_cable_and_r() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, NO_STATION, false);
    at_list_no_adapter(&mut r);
    let out = render(&mut r.app, 100, 30);
    assert!(out.contains(i18n::strings(Lang::Es).net_no_adapter), "{out}");
    r.online.set(true);
    press(&mut r.app, "r");
    assert_eq!(r.app.screen, Screen::Step(StepId::Distro));
    assert!(r.app.inv.online);
}

fn at_list_no_adapter(r: &mut Rig) {
    press(&mut r.app, "enter");
    r.app.tick(Duration::ZERO);
    assert_eq!(r.app.network.phase, Phase::NoAdapter);
}

#[test]
fn r_without_a_cable_scans_again() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "r");
    assert_eq!(r.app.network.phase, Phase::Scanning);
    assert!(r.app.busy());
    r.app.tick(Duration::ZERO);
    assert_eq!(r.app.network.phase, Phase::List);
}

#[test]
fn without_a_live_session_wifi_is_unavailable() {
    let mut inv = fixture_inventory();
    inv.online = false;
    let mut a = App::new(inv, SIM, Lang::En, None, None);
    press(&mut a, "enter");
    assert_eq!(a.network.phase, Phase::Unavailable);
    assert!(!a.busy());
    let out = render(&mut a, 100, 30);
    assert!(out.contains("Wi-Fi can only be set up from the live ISO."), "{out}");
    press(&mut a, "c");
    assert_eq!(a.screen, Screen::Step(StepId::Distro));
}

#[test]
fn esc_goes_back_one_level() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "enter abc esc");
    assert_eq!(r.app.network.phase, Phase::List);
    assert!(r.app.network.passphrase.expose().is_empty());
    press(&mut r.app, "esc");
    assert_eq!(r.app.screen, Screen::Welcome);
}

#[test]
fn a_loaded_plan_returns_to_the_summary_and_real_mode_starts_on_welcome() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    r.app = {
        let mut inv = fixture_inventory();
        inv.online = false;
        let live = r.app.live.take().unwrap();
        App::new(inv, SIM, Lang::Es, Some(fixture_plan()), None).with_live(live)
    };
    assert_eq!(r.app.screen, Screen::Step(StepId::Summary));
    r.app.screen = Screen::Welcome;
    at_list(&mut r);
    press(&mut r.app, "enter hunter22 enter");
    r.app.tick(Duration::ZERO);
    assert_eq!(r.app.screen, Screen::Step(StepId::Summary));

    let mut inv = fixture_inventory();
    inv.online = false;
    let real = App::new(inv, Mode::Real, Lang::Es, Some(fixture_plan()), None);
    assert_eq!(real.screen, Screen::Welcome);
}

#[test]
fn pasting_into_the_passphrase_drops_newlines() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "enter");
    r.app.paste("hunter22\n\r");
    assert_eq!(r.app.network.passphrase.expose(), "hunter22");
    assert_eq!(r.app.network.phase, Phase::Passphrase);
}

#[test]
fn the_passphrase_never_shows_in_debug_output() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), SIM, Lang::Es, OBJECTS, false);
    at_list(&mut r);
    press(&mut r.app, "enter hunter22");
    assert!(!format!("{:?}", r.app.network).contains("hunter22"));
}

/// The whole of every string of the screen shows at both sizes in both languages.
#[test]
fn the_list_and_the_passphrase_show_in_full_at_both_sizes() {
    for (lang, w, h) in [(Lang::Es, 80, 24), (Lang::Es, 100, 30), (Lang::En, 80, 24), (Lang::En, 100, 30)] {
        let s = i18n::strings(lang);
        let t = tempfile::tempdir().unwrap();
        let mut r = rig(t.path(), SIM, lang, OBJECTS, false);
        at_list(&mut r);
        let out = render(&mut r.app, w, h);
        let lines: Vec<&str> = out.lines().collect();
        for want in [s.net_title, s.net_sub] {
            assert!(lines.iter().any(|l| l.trim() == want), "{lang:?} {w}x{h}: {want}\n{out}");
        }
        assert!(out.contains(&format!("◆ {}", s.net_step)), "{out}");
        for (i, (ssid, bars, sec)) in
            [("Casa", "▂▄▆█", "WPA"), ("Café 5G", "▂▄▆█", "WPA"), ("Cafe Libre", "▂▄▆█", s.net_open)].iter().enumerate()
        {
            let _ = bars;
            let row = lines.iter().find(|l| l.contains(ssid)).unwrap_or_else(|| panic!("{ssid}\n{out}"));
            let marker = if i == 0 { "▌ ◉" } else { "○" };
            assert!(row.contains(marker) && row.contains(sec), "{row}");
        }
        let uni = lines.iter().find(|l| l.contains("Uni")).unwrap();
        assert!(uni.contains(&format!("Enterprise  {}", s.net_unsupported)), "{uni}");
        let bar = format!(
            "↑↓ {}   Enter {}   r {}   Esc {}   c {}",
            s.key_choose, s.key_connect, s.key_rescan, s.key_back, s.key_offline
        );
        assert!(lines.last().unwrap().contains(&bar), "{lang:?} {w}x{h}\n{out}");
        if (w, h) == (100, 30) {
            insta::assert_snapshot!(format!("list_{}_100x30", if lang == Lang::Es { "es" } else { "en" }), out);
        }

        press(&mut r.app, "enter hunter22");
        let out = render(&mut r.app, w, h);
        let prompt = s.net_pass_prompt.replace("{}", "Casa");
        assert!(out.lines().any(|l| l.trim() == prompt), "{out}");
        assert!(out.contains("› ••••••••▏"), "{out}");
        assert!(!out.contains("hunter22"));
        let bar = format!("Enter {}   Esc {}", s.key_connect, s.key_back);
        assert!(out.lines().last().unwrap().contains(&bar), "{out}");
        if (w, h) == (100, 30) && lang == Lang::Es {
            insta::assert_snapshot!("passphrase_es_100x30", out);
        }
        press(&mut r.app, "bs bs bs bs bs bs bs bs short enter");
        let out = render(&mut r.app, w, h);
        assert!(out.lines().any(|l| l.trim() == s.net_pass_rule), "{lang:?} {w}x{h}\n{out}");
    }
}

#[test]
fn scanning_and_connecting_messages_show_in_full() {
    for (lang, w, h) in [(Lang::Es, 80, 24), (Lang::En, 80, 24), (Lang::Es, 100, 30), (Lang::En, 100, 30)] {
        let s = i18n::strings(lang);
        let t = tempfile::tempdir().unwrap();
        let mut r = rig(t.path(), SIM, lang, OBJECTS, false);
        press(&mut r.app, "enter");
        assert!(render(&mut r.app, w, h).lines().any(|l| l.trim() == s.net_scanning));
        r.app.tick(Duration::ZERO);
        press(&mut r.app, "enter hunter22 enter");
        let want = s.net_connecting.replace("{}", "Casa");
        assert!(render(&mut r.app, w, h).lines().any(|l| l.trim() == want));
    }
}

#[test]
fn a_connect_failure_shows_in_full() {
    for (lang, w, h, lead) in [(Lang::Es, 80, 24, "No se pudo conectar: "), (Lang::En, 100, 30, "Could not connect: ")]
    {
        let t = tempfile::tempdir().unwrap();
        let mut r = rig(t.path(), Mode::Real, lang, OBJECTS, true);
        at_list(&mut r);
        press(&mut r.app, "enter wrongpass1 enter");
        r.app.tick(Duration::ZERO);
        let out = render(&mut r.app, w, h);
        let want = format!("{lead}Operation failed");
        assert!(out.lines().any(|l| l.trim() == want), "{out}");
    }
}
