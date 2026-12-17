mod common;

use common::RecordingRunner;
use flux_iso::engine::exec::Secret;
use flux_iso::live::wifi::{
    self, ConnectError, Network, Security, iwd_profile_name, parse_networks, parse_stations, valid_passphrase,
};
use flux_iso::live::{Live, Session};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

const OBJECTS: &str = include_str!("fixtures/iwd/objects.json");
const KNOWN: &str = include_str!("fixtures/iwd/objects-known.json");
const NO_STATION: &str = include_str!("fixtures/iwd/objects-no-station.json");
const ORDERED: &str = include_str!("fixtures/iwd/ordered.json");
const STATION: &str = "/net/connman/iwd/0/4";

fn key(args: &[&str]) -> String {
    format!("busctl {}", args.join(" "))
}

fn live(dir: &Path, rec: RecordingRunner) -> Live {
    let mut l = Live::new(Session::Console, dir.to_path_buf(), dir.join("run"), Box::new(rec));
    l.pause = |_: Duration| {};
    l
}

fn net(ssid: &str, security: Security, path: &str) -> Network {
    Network { path: path.into(), ssid: ssid.into(), security, bars: 4, connected: false, known: false }
}

const CASA: &str = "/net/connman/iwd/0/4/0_x";

fn casa_runner() -> RecordingRunner {
    let connect = key(&wifi::connect_args(CASA));
    RecordingRunner {
        outputs: HashMap::from([(key(&wifi::objects_args()), vec![OBJECTS.to_string(), KNOWN.to_string()])]),
        online_after: Some(connect),
        ..Default::default()
    }
}

#[test]
fn stations_come_with_their_device_name() {
    let s = parse_stations(OBJECTS).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].path.as_str(), s[0].device.as_str(), s[0].scanning), (STATION, "wlan0", false));
    assert!(parse_stations(NO_STATION).unwrap().is_empty());
    assert!(parse_stations("not json").is_err());
}

#[test]
fn networks_keep_the_order_of_iwd_with_bars_and_security() {
    let n = parse_networks(OBJECTS, ORDERED, STATION).unwrap();
    let ssids: Vec<_> = n.iter().map(|n| n.ssid.as_str()).collect();
    assert_eq!(ssids, ["Casa", "Café 5G", "Cafe Libre", "Uni"]);
    assert_eq!(n.iter().map(|n| n.bars).collect::<Vec<_>>(), [4, 3, 2, 1]);
    assert_eq!(n[3].security, Security::Enterprise);
    assert_eq!(n[2].security, Security::Open);
    assert!(n.iter().all(|n| !n.known));
    let k = parse_networks(KNOWN, ORDERED, STATION).unwrap();
    assert_eq!(k.iter().map(|n| n.known).collect::<Vec<_>>(), [true, true, false, false]);
}

#[test]
fn profile_names_follow_iwd() {
    assert_eq!(iwd_profile_name("Casa", Security::Psk), "Casa.psk");
    assert_eq!(iwd_profile_name("Café 5G", Security::Psk), "=436166c3a9203547.psk");
    assert_eq!(iwd_profile_name("Cafe Libre", Security::Open), "Cafe Libre.open");
    assert!(iwd_profile_name("=x", Security::Psk).starts_with("=3d"));
    assert!(!iwd_profile_name("a/../b\"c", Security::Psk).contains('/'));
}

#[test]
fn passphrase_rules() {
    assert!(!valid_passphrase("1234567"));
    assert!(valid_passphrase("12345678"));
    assert!(valid_passphrase(&"a".repeat(63)));
    assert!(!valid_passphrase(&"a".repeat(64)));
    assert!(!valid_passphrase("contraseña1"));
}

#[test]
fn the_passphrase_never_shows_in_debug() {
    let s = Secret::new("hunter22");
    assert!(!format!("{s:?}").contains("hunter22"));
    let e = ConnectError::Failed("Operation failed".into());
    assert!(!format!("{e:?} {:?}", net("Casa", Security::Psk, CASA)).contains("hunter22"));
}

#[test]
fn connect_writes_the_profile_and_keeps_the_passphrase_out_of_argv() {
    let t = tempfile::tempdir().unwrap();
    let rec = casa_runner();
    let calls = rec.calls.clone();
    let l = live(t.path(), rec);
    let r = l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new("hunter22")));
    assert_eq!(r, Ok(()));
    let file = t.path().join("var/lib/iwd/Casa.psk");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[Security]\nPassphrase=hunter22\n");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    let calls = calls.borrow();
    assert!(calls.iter().all(|c| !c.contains("hunter22")), "{calls:?}");
    assert!(calls.contains(&key(&wifi::connect_args(CASA))));
}

#[test]
fn a_refused_connection_deletes_its_profile() {
    let t = tempfile::tempdir().unwrap();
    let mut rec = casa_runner();
    rec.failures.insert(key(&wifi::connect_args(CASA)), "Call failed: Operation failed\n".into());
    let l = live(t.path(), rec);
    let r = l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new("wrongpass")));
    assert_eq!(r, Err(ConnectError::Failed("Operation failed".into())));
    assert!(!t.path().join("var/lib/iwd/Casa.psk").exists());
}

#[test]
fn a_refused_retry_restores_the_previous_profile() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("var/lib/iwd");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Casa.psk"), "[Security]\nPassphrase=oldpass99\n").unwrap();
    let mut rec = casa_runner();
    rec.failures.insert(key(&wifi::connect_args(CASA)), "Call failed: Operation failed".into());
    let l = live(t.path(), rec);
    let r = l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new("wrongpass")));
    assert!(r.is_err());
    assert_eq!(std::fs::read_to_string(dir.join("Casa.psk")).unwrap(), "[Security]\nPassphrase=oldpass99\n");
}

#[test]
fn no_internet_after_connecting() {
    let t = tempfile::tempdir().unwrap();
    let mut rec = casa_runner();
    rec.online_after = None;
    let l = live(t.path(), rec);
    let r = l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new("hunter22")));
    assert_eq!(r, Err(ConnectError::NoInternet));
}

#[test]
fn open_networks_get_no_profile_and_enterprise_is_unsupported() {
    let t = tempfile::tempdir().unwrap();
    let open = "/net/connman/iwd/0/4/2_x";
    let rec = RecordingRunner { online_after: Some(key(&wifi::connect_args(open))), ..Default::default() };
    let l = live(t.path(), rec);
    assert_eq!(l.wifi_connect(&net("Cafe Libre", Security::Open, open), None), Ok(()));
    assert!(!t.path().join("var/lib/iwd").exists());
    let uni = net("Uni", Security::Enterprise, "/net/connman/iwd/0/4/3_x");
    assert_eq!(l.wifi_connect(&uni, None), Err(ConnectError::Unsupported));
}

#[test]
fn scan_without_a_station_does_not_scan() {
    let t = tempfile::tempdir().unwrap();
    let rec = RecordingRunner {
        outputs: HashMap::from([(key(&wifi::objects_args()), vec![NO_STATION.to_string()])]),
        ..Default::default()
    };
    let calls = rec.calls.clone();
    let l = live(t.path(), rec);
    assert_eq!(l.wifi_scan(), Ok((None, vec![])));
    assert!(calls.borrow().iter().all(|c| !c.contains("Scan")));
}

#[test]
fn read_and_scan_calls_have_a_short_timeout() {
    assert_eq!(wifi::objects_args()[0], "--timeout=5");
    assert_eq!(wifi::ordered_args(STATION)[0], "--timeout=5");
    assert_eq!(wifi::scan_args(STATION)[0], "--timeout=5");
}

#[test]
fn scan_lists_the_networks() {
    let t = tempfile::tempdir().unwrap();
    let rec = RecordingRunner {
        outputs: HashMap::from([
            (key(&wifi::objects_args()), vec![OBJECTS.to_string()]),
            (key(&wifi::ordered_args(STATION)), vec![ORDERED.to_string()]),
        ]),
        ..Default::default()
    };
    let calls = rec.calls.clone();
    let (st, nets) = live(t.path(), rec).wifi_scan().unwrap();
    assert_eq!(st.unwrap().device, "wlan0");
    assert_eq!(nets.len(), 4);
    assert!(calls.borrow().contains(&key(&wifi::scan_args(STATION))));
}

#[test]
fn an_invalid_passphrase_is_refused_before_anything_is_written() {
    let t = tempfile::tempdir().unwrap();
    let rec = casa_runner();
    let calls = rec.calls.clone();
    let l = live(t.path(), rec);
    for bad in ["good1234\nAutoConnect=true", "short", "contraseña1"] {
        let r = l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new(bad)));
        assert!(matches!(r, Err(ConnectError::Failed(_))), "{bad}");
    }
    assert!(!t.path().join("var/lib/iwd").exists());
    assert!(calls.borrow().is_empty());
}

#[test]
fn a_passphrase_with_a_leading_space_and_a_backslash_survives_iwd_and_networkmanager() {
    use flux_iso::engine::wifi::{iwd_passphrase, nm_profile};
    let t = tempfile::tempdir().unwrap();
    let l = live(t.path(), casa_runner());
    let pass = " pw\\x   ";
    l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new(pass))).unwrap();
    let text = std::fs::read_to_string(t.path().join("var/lib/iwd/Casa.psk")).unwrap();
    assert_eq!(text, "[Security]\nPassphrase=\\spw\\\\x\\s\\s\\s\n");
    let read = iwd_passphrase(&text).unwrap();
    assert_eq!(read.expose(), pass);
    let body = nm_profile("Casa", read);
    assert!(body.expose().contains("psk=\\spw\\\\x\\s\\s\\s\n"), "{}", body.expose());
    assert!(body.redacted().contains("<oculta>") && !body.redacted().contains("pw"));
}

#[test]
fn after_a_refusal_the_retry_waits_for_iwd_to_forget_the_profile() {
    let t = tempfile::tempdir().unwrap();
    let mut rec = casa_runner();
    // objects reads: 1 not known (write wait is satisfied by 2nd), then still known after the refusal, then gone.
    rec.outputs.insert(key(&wifi::objects_args()), vec![OBJECTS.into(), KNOWN.into(), KNOWN.into(), OBJECTS.into()]);
    rec.failures.insert(key(&wifi::connect_args(CASA)), "Call failed: Operation failed".into());
    let calls = rec.calls.clone();
    let l = live(t.path(), rec);
    assert!(l.wifi_connect(&net("Casa", Security::Psk, CASA), Some(&Secret::new("wrongpass"))).is_err());
    let reads = calls.borrow().iter().filter(|c| **c == key(&wifi::objects_args())).count();
    assert_eq!(reads, 4, "polled until the known entry was gone");
    assert!(!t.path().join("var/lib/iwd/Casa.psk").exists());
}
