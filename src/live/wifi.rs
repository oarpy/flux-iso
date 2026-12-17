//! Wi-Fi on the live system, through iwd over `busctl`. The passphrase reaches iwd only through its
//! profile file (mode 0600), never through a command line.

use super::Live;
use crate::engine::exec::Secret;
use crate::engine::wifi::{escape_keyfile_value, iwd_file_name};
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

const BUS: &str = "net.connman.iwd";
const STATION_IFACE: &str = "net.connman.iwd.Station";
const NETWORK_IFACE: &str = "net.connman.iwd.Network";
const DEVICE_IFACE: &str = "net.connman.iwd.Device";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Psk,
    Enterprise,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub path: String,
    pub device: String,
    pub scanning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub path: String,
    pub ssid: String,
    pub security: Security,
    pub bars: u8,
    pub connected: bool,
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    Failed(String),
    NoInternet,
    Unsupported,
}

pub fn objects_args() -> [&'static str; 7] {
    ["--timeout=5", "--json=short", "call", BUS, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects"]
}

pub fn ordered_args(station: &str) -> [&str; 7] {
    ["--timeout=5", "--json=short", "call", BUS, station, STATION_IFACE, "GetOrderedNetworks"]
}

pub fn scan_args(station: &str) -> [&str; 6] {
    ["--timeout=5", "call", BUS, station, STATION_IFACE, "Scan"]
}

pub fn connect_args(network: &str) -> [&str; 6] {
    ["--timeout=30", "call", BUS, network, NETWORK_IFACE, "Connect"]
}

/// The out-argument of a `busctl --json=short` call: the first element of the top-level `data`.
fn first_out(json: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("busctl output: {e}"))?;
    v.get("data").and_then(|d| d.get(0)).cloned().ok_or_else(|| "busctl output: no data".to_string())
}

/// One property of an interface, unwrapped from its `{"type", "data"}` variant.
fn prop<'a>(ifaces: &'a Value, iface: &str, name: &str) -> Option<&'a Value> {
    ifaces.get(iface)?.get(name)?.get("data")
}

fn objects(json: &str) -> Result<serde_json::Map<String, Value>, String> {
    match first_out(json)? {
        Value::Object(m) => Ok(m),
        _ => Err("busctl output: objects are not a dictionary".into()),
    }
}

pub fn parse_stations(objects_json: &str) -> Result<Vec<Station>, String> {
    let mut out: Vec<Station> = objects(objects_json)?
        .iter()
        .filter(|(_, ifaces)| ifaces.get(STATION_IFACE).is_some())
        .map(|(path, ifaces)| Station {
            path: path.clone(),
            device: prop(ifaces, DEVICE_IFACE, "Name").and_then(Value::as_str).unwrap_or_default().to_string(),
            scanning: prop(ifaces, STATION_IFACE, "Scanning").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn bars(signal: i64) -> u8 {
    match signal {
        s if s >= -6000 => 4,
        s if s >= -6700 => 3,
        s if s >= -7500 => 2,
        _ => 1,
    }
}

fn security(kind: &str) -> Security {
    match kind {
        "open" => Security::Open,
        "psk" => Security::Psk,
        "8021x" => Security::Enterprise,
        _ => Security::Other,
    }
}

/// The networks of `station`, strongest first (the order of `GetOrderedNetworks`).
pub fn parse_networks(objects_json: &str, ordered_json: &str, station: &str) -> Result<Vec<Network>, String> {
    let objs = objects(objects_json)?;
    let ordered = first_out(ordered_json)?;
    let mut out = Vec::new();
    for entry in ordered.as_array().ok_or("busctl output: ordered networks are not a list")? {
        let (Some(path), Some(signal)) = (entry.get(0).and_then(Value::as_str), entry.get(1).and_then(Value::as_i64))
        else {
            continue;
        };
        let Some(ifaces) = objs.get(path) else { continue };
        if ifaces.get(NETWORK_IFACE).is_none() {
            continue;
        }
        if prop(ifaces, NETWORK_IFACE, "Device").and_then(Value::as_str).is_some_and(|d| d != station) {
            continue;
        }
        out.push(Network {
            path: path.to_string(),
            ssid: prop(ifaces, NETWORK_IFACE, "Name").and_then(Value::as_str).unwrap_or_default().to_string(),
            security: security(prop(ifaces, NETWORK_IFACE, "Type").and_then(Value::as_str).unwrap_or_default()),
            bars: bars(signal),
            connected: prop(ifaces, NETWORK_IFACE, "Connected").and_then(Value::as_bool).unwrap_or(false),
            known: prop(ifaces, NETWORK_IFACE, "KnownNetwork").is_some(),
        });
    }
    Ok(out)
}

fn is_known(objects_json: &str, network: &str) -> bool {
    objects(objects_json)
        .ok()
        .and_then(|o| o.get(network).map(|i| prop(i, NETWORK_IFACE, "KnownNetwork").is_some()))
        .unwrap_or(false)
}

/// iwd's profile file name for an SSID: its own naming rules (`iwd.network(5)`) plus the security extension.
pub fn iwd_profile_name(ssid: &str, security: Security) -> String {
    let ext = if security == Security::Open { "open" } else { "psk" };
    format!("{}.{ext}", iwd_file_name(ssid))
}

/// A WPA passphrase: 8 to 63 printable ASCII characters.
pub fn valid_passphrase(p: &str) -> bool {
    (8..=63).contains(&p.chars().count()) && p.chars().all(|c| ('\u{20}'..='\u{7e}').contains(&c))
}

/// Writes the profile with mode 0600 set at creation; returns the previous content, if there was a file.
fn write_profile(path: &PathBuf, passphrase: &Secret) -> std::io::Result<Option<Vec<u8>>> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let dir = path.parent().expect("profile has a parent");
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let previous = std::fs::read(path).ok();
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(format!("[Security]\nPassphrase={}\n", escape_keyfile_value(passphrase.expose())).as_bytes())?;
    Ok(previous)
}

impl Live {
    fn busctl(&self, args: &[&str]) -> std::io::Result<String> {
        self.runner.output("busctl", args)
    }

    fn read_objects(&self) -> Result<String, String> {
        self.busctl(&objects_args()).map_err(|e| e.to_string())
    }

    /// Polls (at most 10 x 200 ms) until iwd's `KnownNetwork` state of `network` equals `want`.
    fn wait_known(&self, network: &str, want: bool) {
        for _ in 0..10 {
            if self.read_objects().is_ok_and(|o| is_known(&o, network) == want) {
                return;
            }
            (self.pause)(Duration::from_millis(200));
        }
    }

    /// The Wi-Fi station and its networks. No station (no Wi-Fi hardware) is not an error.
    pub fn wifi_scan(&self) -> Result<(Option<Station>, Vec<Network>), String> {
        let mut objs = self.read_objects()?;
        let Some(first) = parse_stations(&objs)?.into_iter().next() else { return Ok((None, vec![])) };
        let _ = self.busctl(&scan_args(&first.path));
        let mut station = first;
        for _ in 0..8 {
            objs = self.read_objects()?;
            match parse_stations(&objs)?.into_iter().find(|s| s.path == station.path) {
                Some(s) => station = s,
                None => return Ok((None, vec![])),
            }
            if !station.scanning {
                break;
            }
            (self.pause)(Duration::from_millis(500));
        }
        let ordered = self.busctl(&ordered_args(&station.path)).map_err(|e| e.to_string())?;
        let nets = parse_networks(&objs, &ordered, &station.path)?;
        Ok((Some(station), nets))
    }

    /// Joins `net`. A PSK network gets its profile written first (iwd reads the passphrase from it);
    /// a failed attempt leaves no new or changed profile behind.
    pub fn wifi_connect(&self, net: &Network, passphrase: Option<&Secret>) -> Result<(), ConnectError> {
        if matches!(net.security, Security::Enterprise | Security::Other) {
            return Err(ConnectError::Unsupported);
        }
        let mut undo: Option<(PathBuf, Option<Vec<u8>>)> = None;
        if net.security == Security::Psk {
            let pass = passphrase.ok_or_else(|| ConnectError::Failed("passphrase required".into()))?;
            if !valid_passphrase(pass.expose()) {
                return Err(ConnectError::Failed("invalid passphrase".into()));
            }
            let path = self.root.join("var/lib/iwd").join(iwd_profile_name(&net.ssid, net.security));
            let previous = write_profile(&path, pass).map_err(|e| ConnectError::Failed(e.kind().to_string()))?;
            let previous_existed = previous.is_some();
            undo = Some((path, previous));
            // A network iwd already knows may still hold the old passphrase: give it a beat to re-read the file.
            if previous_existed {
                (self.pause)(Duration::from_millis(200));
            }
            self.wait_known(&net.path, true);
        }
        if let Err(e) = self.busctl(&connect_args(&net.path)) {
            if let Some((path, previous)) = undo {
                let existed = previous.is_some();
                match previous {
                    Some(bytes) => drop(std::fs::write(&path, bytes)),
                    None => drop(std::fs::remove_file(&path)),
                }
                // iwd drops (or re-reads) the profile asynchronously: let it catch up before a retry.
                self.wait_known(&net.path, existed);
            }
            let msg = e.to_string();
            let msg = msg.find("Call failed: ").map_or(msg.as_str(), |i| &msg[i + "Call failed: ".len()..]);
            return Err(ConnectError::Failed(msg.trim().to_string()));
        }
        for attempt in 0..5 {
            if self.runner.online() {
                return Ok(());
            }
            if attempt < 4 {
                (self.pause)(Duration::from_secs(1));
            }
        }
        Err(ConnectError::NoInternet)
    }
}
