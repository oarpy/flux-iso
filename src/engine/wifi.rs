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

/// A value for an iwd profile or a NetworkManager keyfile (both GKeyFile style): backslash, tab, CR and LF
/// are escaped, and a leading or trailing space is written `\s` (leading whitespace is ignored on reading).
pub fn escape_keyfile_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let trailing = v.trim_end_matches(' ').chars().count();
    for (i, c) in v.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            ' ' if i == 0 || i >= trailing => out.push_str("\\s"),
            c => out.push(c),
        }
    }
    out
}

/// Reverses [`escape_keyfile_value`]; unescaped leading whitespace is dropped, unknown escapes stay as written.
pub fn unescape_keyfile_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.trim_start().chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `Passphrase=` of the `[Security]` section, else `PreSharedKey=`.
pub fn iwd_passphrase(profile: &str) -> Option<Secret> {
    let (mut in_security, mut pass, mut psk) = (false, None, None);
    for line in profile.lines().map(str::trim_start) {
        if line.starts_with('[') {
            in_security = line.trim_end() == "[Security]";
        } else if in_security && let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Passphrase" if pass.is_none() => pass = Some(unescape_keyfile_value(v)),
                "PreSharedKey" if psk.is_none() => psk = Some(unescape_keyfile_value(v)),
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
    let ssid = escape_keyfile_value(ssid);
    FileBody(vec![
        Part::Text(format!(
            "[connection]\nid={ssid}\ntype=wifi\nautoconnect=true\n\n[wifi]\nmode=infrastructure\nssid={ssid}\n\n\
[wifi-security]\nkey-mgmt=wpa-psk\npsk="
        )),
        Part::Secret(Secret::new(escape_keyfile_value(psk.expose()))),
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
    fn keyfile_escapes_round_trip() {
        assert_eq!(escape_keyfile_value(" pw\\x "), "\\spw\\\\x\\s");
        assert_eq!(escape_keyfile_value("a\tb\r\n"), "a\\tb\\r\\n");
        for v in [" pw\\x ", "a\\sb", "\\", "x\ty"] {
            assert_eq!(unescape_keyfile_value(&escape_keyfile_value(v)), v);
        }
        assert_eq!(unescape_keyfile_value("  lead"), "lead");
        let p = iwd_passphrase("[Security]\nPassphrase=\\spw\\\\x \n").unwrap();
        assert_eq!(p.expose(), " pw\\x ");
    }

    #[test]
    fn nm_profile_escapes_the_names() {
        let body = nm_profile(" a\\b", Secret::new("s3cret"));
        assert!(body.expose().contains("id=\\sa\\\\b\n") && body.expose().contains("ssid=\\sa\\\\b\n"));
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
