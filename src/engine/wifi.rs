//! Wi-Fi: find the network the live system is on and read its key from iwd's profile.

use crate::engine::exec::{FileBody, Part, Secret};

/// The first `ssid <name>` line of `iw dev`; `\xNN` escapes are decoded as UTF-8.
pub fn connected_ssid(iw_dev: &str) -> Option<String> {
    iw_dev.lines().find_map(|line| {
        let name = line.trim_start().strip_prefix("ssid ")?;
        (!name.is_empty()).then(|| decode_escapes(name))
    })
}

fn decode_escapes(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'\\' && b.get(i + 1) == Some(&b'x'))
            .then(|| s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(v) => {
                out.push(v);
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// iwd's profile name (without `.psk`), per iwd.network(5): the ssid verbatim when it is only ASCII
/// alphanumerics, spaces, `_` or `-`, else `=` + lowercase hex of its bytes.
pub fn iwd_file_name(ssid: &str) -> String {
    if !ssid.is_empty() && ssid.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-')) {
        ssid.to_string()
    } else {
        let hex: String = ssid.bytes().map(|b| format!("{b:02x}")).collect();
        format!("={hex}")
    }
}

/// `Passphrase=` of the `[Security]` section, else `PreSharedKey=`.
pub fn iwd_passphrase(profile: &str) -> Option<Secret> {
    let (mut in_security, mut pass, mut psk) = (false, None, None);
    for line in profile.lines().map(str::trim) {
        if line.starts_with('[') {
            in_security = line == "[Security]";
        } else if in_security && let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Passphrase" if pass.is_none() => pass = Some(v.to_string()),
                "PreSharedKey" if psk.is_none() => psk = Some(v.to_string()),
                _ => {}
            }
        }
    }
    pass.or(psk).filter(|v| !v.is_empty()).map(Secret::new)
}

/// A safe NetworkManager profile file name (without `.nmconnection`).
pub fn nm_file_name(ssid: &str) -> String {
    let mut name: String = ssid.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    if name.starts_with('.') {
        name.replace_range(0..1, "_");
    }
    name
}

pub fn nm_profile(ssid: &str, psk: Secret) -> FileBody {
    FileBody(vec![
        Part::Text(format!(
            "[connection]\nid={ssid}\ntype=wifi\nautoconnect=true\n\n[wifi]\nmode=infrastructure\nssid={ssid}\n\n\
[wifi-security]\nkey-mgmt=wpa-psk\npsk="
        )),
        Part::Secret(psk),
        Part::Text("\n\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n".into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const IW: &str = include_str!("../../tests/fixtures/iw-dev.txt");

    #[test]
    fn ssid_from_iw_dev() {
        assert_eq!(connected_ssid(IW).as_deref(), Some("HomeNet"));
        assert_eq!(connected_ssid("\t\tssid My Net\n").as_deref(), Some("My Net"));
        assert_eq!(connected_ssid("\t\tssid Caf\\xc3\\xa9\n").as_deref(), Some("Café"));
        assert_eq!(connected_ssid("phy#0\n\tInterface eth0\n\t\ttype managed\n"), None);
        assert_eq!(connected_ssid(""), None);
    }

    #[test]
    fn iwd_names() {
        assert_eq!(iwd_file_name("HomeNet"), "HomeNet");
        assert_eq!(iwd_file_name("Home Wifi"), "Home Wifi");
        assert_eq!(iwd_file_name("Café 5G"), "=436166c3a9203547");
        assert_eq!(iwd_file_name("a.b"), "=612e62");
        assert_eq!(iwd_file_name("a/b"), "=612f62");
    }

    #[test]
    fn passphrase_or_psk() {
        let p = iwd_passphrase("[Security]\nPassphrase=pw one\n").unwrap();
        assert_eq!(p.expose(), "pw one");
        let k = iwd_passphrase("[Settings]\nAutoConnect=true\n[Security]\nPreSharedKey=abcd\n").unwrap();
        assert_eq!(k.expose(), "abcd");
        let both = iwd_passphrase("[Security]\nPreSharedKey=abcd\nPassphrase=pw\n").unwrap();
        assert_eq!(both.expose(), "pw");
        assert!(iwd_passphrase("[Security]\nFoo=1\n").is_none());
        assert!(iwd_passphrase("Passphrase=outside\n").is_none());
    }

    #[test]
    fn nm_names() {
        assert_eq!(nm_file_name("a/b"), "a_b");
        assert_eq!(nm_file_name(".x"), "_x");
        assert_eq!(nm_file_name("My Net"), "My Net");
    }

    #[test]
    fn profile_hides_the_key() {
        let body = nm_profile("HomeNet", Secret::new("s3cret"));
        assert!(body.redacted().contains("psk=<oculta>\n"));
        assert!(!body.redacted().contains("s3cret") && body.expose().contains("psk=s3cret\n"));
        assert!(body.redacted().starts_with("[connection]\nid=HomeNet\ntype=wifi\nautoconnect=true\n"));
    }
}
