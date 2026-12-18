mod common;

use common::render::render_to_string;
use flux_iso::i18n::{self, Lang};
use flux_iso::plan::StepId;
use flux_iso::ui::theme::{Depth, Theme};
use flux_iso::ui::widgets::*;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders};

fn theme() -> Theme {
    Theme::new(Depth::True)
}

#[test]
fn fit_truncates_by_display_width() {
    assert_eq!(fit("Samsung SSD 990 PRO 2TB", 10), "Samsung S…");
    assert_eq!(fit("short", 10), "short");
    assert_eq!(fit("anything", 0), "");
    let f = fit("日本語ディスク", 7);
    assert_eq!(f, "日本語…");
    assert!(unicode_width::UnicodeWidthStr::width(f.as_str()) <= 7);
}

#[test]
fn screen_chrome_100x30() {
    let s = i18n::strings(Lang::Es);
    let mut values: [Option<String>; StepId::COUNT] = Default::default();
    values[0] = Some("CachyOS".into());
    values[1] = Some("es_AR · latam".into());
    let out = render_to_string(
        |f| {
            let t = theme();
            let area = f.area();
            let buf = f.buffer_mut();
            header(
                Rect::new(0, 0, area.width, 3),
                buf,
                &t,
                s.app_title,
                "◆ CachyOS  ·  paso 4 de 7",
                Some(s.sim_badge),
            );
            progress_bar(Rect::new(0, 3, area.width, 1), buf, &t, 3.0 / 7.0);
            step_rail(Rect::new(0, 5, 34, 12), buf, &t, s, StepId::Disk, &values);
            key_bar(
                Rect::new(0, area.height - 1, area.width, 1),
                buf,
                &t,
                &[("Tab", s.key_switch), ("↑↓", s.key_choose), ("Enter", s.key_next), ("Esc", s.key_back)],
                Some(s.sim_badge),
            );
        },
        100,
        30,
    );
    insta::assert_snapshot!(out);
}

#[test]
fn too_small_60x20_spanish() {
    let s = i18n::strings(Lang::Es);
    let out = render_to_string(
        |f| {
            let area = f.area();
            too_small(area, f.buffer_mut(), &theme(), s)
        },
        60,
        20,
    );
    assert!(out.contains(s.too_small_title));
    insta::assert_snapshot!(out);
}

#[test]
fn lists_80x24() {
    let out = render_to_string(
        |f| {
            let t = theme();
            let buf = f.buffer_mut();
            let radio = RadioList {
                items: vec![
                    ListItem::new("Español (Argentina)").tag("es_AR.UTF-8"),
                    ListItem::new("Español (España)").tag("es_ES.UTF-8"),
                ],
                cursor: 0,
                selected: Some(0),
            };
            radio.render(Rect::new(0, 0, 50, 2), buf, &t);
            let filter =
                FilterList { query: "es_", focused: true, shown: 2, total: 40, of_word: "de", list: radio_clone() };
            filter.render(Rect::new(0, 3, 50, 4), buf, &t);
            let rows = vec![
                CheckRow::Section { label: "Opcionales".into(), note: Some("con memoria Engram".into()) },
                CheckRow::Item { label: "kitty".into(), tag: Some("terminal".into()), checked: true },
                CheckRow::Item { label: "gimp".into(), tag: None, checked: false },
            ];
            CheckList { rows, cursor: 1 }.render(Rect::new(0, 8, 50, 3), buf, &t);
            TextInput { label: "Nombre del equipo", value: "flux-pc", masked: false, focused: true, label_width: 18 }
                .render(Rect::new(0, 12, 50, 1), buf, &t);
            TextInput { label: "Contraseña", value: "hunter2", masked: true, focused: false, label_width: 18 }.render(
                Rect::new(0, 13, 50, 1),
                buf,
                &t,
            );
        },
        50,
        14,
    );
    insta::assert_snapshot!(out);
}

fn radio_clone() -> RadioList<'static> {
    RadioList {
        items: vec![ListItem::new("Latinoamericano").tag("latam"), ListItem::new("Español").tag("es")],
        cursor: 0,
        selected: Some(0),
    }
}

#[test]
fn long_checklist_label_keeps_the_right_border() {
    let label = "Una etiqueta de aplicación muy larga que no entra en el ancho disponible 1234";
    assert!(label.chars().count() >= 70);
    let out = render_to_string(
        |f| {
            let t = theme();
            let area = Rect::new(0, 0, 50, 5);
            let block = Block::default().borders(Borders::ALL);
            let inner = block.inner(area);
            f.render_widget(block, area);
            let rows = vec![
                CheckRow::Item { label: label.into(), tag: Some("12 MB".into()), checked: true },
                CheckRow::Item {
                    label: "日本語ディスク日本語ディスク日本語ディスク日本語ディスク".into(),
                    tag: None,
                    checked: false,
                },
            ];
            CheckList { rows, cursor: 0 }.render(inner, f.buffer_mut(), &t);
        },
        50,
        5,
    );
    for line in out.lines() {
        assert_eq!(unicode_width::UnicodeWidthStr::width(line), 50, "{line:?}");
    }
    insta::assert_snapshot!(out);
}
