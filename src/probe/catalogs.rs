//! Locales, keymaps, time zones and Flux's optional-apps catalog.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct App {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub aur: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AppCategory {
    pub id: String,
    pub label: String,
    #[serde(rename = "packages")]
    pub apps: Vec<App>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct AppCatalog {
    pub categories: Vec<AppCategory>,
}

pub fn apps(json: &str) -> Result<AppCatalog, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid optional-packages.json: {e}"))
}

/// First column of every `SUPPORTED` line ending in ` UTF-8`.
pub fn utf8_locales(supported: &str) -> Vec<String> {
    supported
        .lines()
        .filter(|l| l.ends_with(" UTF-8"))
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

fn collect_keymaps(dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            collect_keymaps(&path, out);
        } else if let Some(stem) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".map.gz")) {
            out.insert(stem.to_string());
        }
    }
}

/// Stems of every `*.map.gz` under `dir`, sorted and deduplicated.
pub fn keymaps(dir: &Path) -> Vec<String> {
    let mut out = BTreeSet::new();
    collect_keymaps(dir, &mut out);
    out.into_iter().collect()
}

/// Third column of `zone1970.tab` (comments skipped), sorted, plus `UTC`.
pub fn timezones(zone1970_tab: &str) -> Vec<String> {
    let mut zones: BTreeSet<String> = zone1970_tab
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').nth(2))
        .map(str::to_string)
        .collect();
    zones.insert("UTC".to_string());
    zones.into_iter().collect()
}

/// Zone for each country in `zone1970.tab`. A row's first code is its main country, so a row that starts
/// with the code wins; otherwise the first row listing it (`CH,DE,LI` must not make Zurich the zone of `DE`).
pub fn zone_by_country(zone1970_tab: &str) -> BTreeMap<String, String> {
    let mut first: BTreeMap<String, String> = BTreeMap::new();
    let mut main: BTreeMap<String, String> = BTreeMap::new();
    for line in zone1970_tab.lines().filter(|l| !l.starts_with('#')) {
        let mut cols = line.split('\t');
        let (Some(countries), Some(zone)) = (cols.next(), cols.nth(1)) else { continue };
        for (i, code) in countries.split(',').enumerate() {
            first.entry(code.to_string()).or_insert_with(|| zone.to_string());
            if i == 0 {
                main.entry(code.to_string()).or_insert_with(|| zone.to_string());
            }
        }
    }
    first.extend(main);
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_zone_per_country() {
        let tab = "#c\nAR\t-3436-05827\tAmerica/Argentina/Buenos_Aires\tBA\nAR\t-3124-06411\tAmerica/Argentina/Cordoba\nDE,DK\t+5230+01322\tEurope/Berlin\n";
        let m = zone_by_country(tab);
        assert_eq!(m["AR"], "America/Argentina/Buenos_Aires");
        assert_eq!(m["DK"], "Europe/Berlin");
        assert!(!m.contains_key("FR"));
    }

    #[test]
    fn main_country_beats_earlier_multi_country_rows() {
        let tab = "CH,DE,LI\t+4723+00832\tEurope/Zurich\nDE,DK,NO,SE,SJ\t+5230+01322\tEurope/Berlin\n";
        let m = zone_by_country(tab);
        assert_eq!(m["DE"], "Europe/Berlin");
        assert_eq!(m["CH"], "Europe/Zurich");
        assert_eq!(m["DK"], "Europe/Berlin");
        assert_eq!(m["LI"], "Europe/Zurich");
    }

    #[test]
    fn locales_keep_utf8_only() {
        let l = utf8_locales("en_US.UTF-8 UTF-8\nes_AR.UTF-8 UTF-8\nes_AR ISO-8859-1\n#x\n");
        assert_eq!(l, ["en_US.UTF-8", "es_AR.UTF-8"]);
    }

    #[test]
    fn keymaps_from_fixture_tree() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/root/usr/share/kbd/keymaps");
        assert_eq!(keymaps(&dir), ["es", "la-latin1", "us"]);
        assert!(keymaps(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn timezones_sorted_with_utc() {
        let tab = include_str!("../../tests/fixtures/root/usr/share/zoneinfo/zone1970.tab");
        let z = timezones(tab);
        assert!(z.contains(&"America/Argentina/Buenos_Aires".to_string()));
        assert!(z.contains(&"UTC".to_string()));
        assert!(z.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn real_catalog() {
        let c = apps(include_str!("../../tests/fixtures/flux/install/optional-packages.json")).unwrap();
        assert_eq!(c.categories.len(), 6);
        assert_eq!(c.categories[0].id, "ai_agents");
        let cc = c.categories[0].apps.iter().find(|a| a.name == "claude-code").unwrap();
        assert!(cc.aur);
        assert!(!c.categories[0].apps.iter().find(|a| a.name == "opencode").unwrap().aur);
    }

    #[test]
    fn bad_catalog_is_an_error() {
        assert!(apps("{}").is_err());
    }
}
