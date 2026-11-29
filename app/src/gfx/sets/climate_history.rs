//! Climate history cards (CWXB-60) from the home NOAA climate station (RCC-ACIS):
//! white Christmas odds, last month's recap, last season's recap and the year in review, each
//! against the 1991–2020 average with its rank among every year on record. 16:9, square and
//! portrait. Built from the station's home point (no fixed places).
use crate::{
    config::{GeoView, Settings},
    gfx::{
        bind::Bindings,
        chart::ChartKind,
        model::{AnimKind, GraphicDoc, Layer, LayerKind},
        text::Align,
    },
};
use chrono::{Datelike, NaiveDate};
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Card {
    WhiteChristmas,
    Month,
    Season,
    Year,
}
const CARDS: [(Card, &str); 4] = [
    (Card::WhiteChristmas, "white_christmas"),
    (Card::Month, "month_recap"),
    (Card::Season, "season_recap"),
    (Card::Year, "year_review"),
];
const FORMATS: [(&str, Option<bool>); 3] = [("", None), ("_square", Some(false)), ("_portrait", Some(true))];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];
/// Monthly elements: mean high, mean low, precipitation, snowfall, days of 90°F or more.
const ELEMS: usize = 5;

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    CARDS
        .iter()
        .flat_map(|(_, c)| FORMATS.iter().map(move |(f, _)| format!("set_climate__{c}{f}")))
        .collect()
}
fn parse_key(key: &str) -> Option<(Card, Option<bool>)> {
    let rest = key.strip_prefix("set_climate__")?;
    for (suffix, format) in FORMATS.iter().rev() {
        if let Some(base) = rest.strip_suffix(suffix) {
            if let Some((card, _)) = CARDS.iter().find(|(_, c)| *c == base) {
                return Some((*card, *format));
            }
        }
    }
    None
}
fn prefix(card: Card) -> String {
    format!("set.climatehist.{}", CARDS.iter().find(|c| c.0 == card).map(|c| c.1).unwrap_or(""))
}

#[derive(Clone, Debug, Default)]
struct History {
    station: String,
    /// ((year, month), [high, low, precip, snow, 90° days]) with None for missing.
    monthly: BTreeMap<(i32, u32), [Option<f64>; ELEMS]>,
    /// Snow depth on Dec 25 by year (inches; trace = 0).
    christmas: Vec<(i32, f64)>,
    /// Last day with data (the recap periods end before it).
    asof: Option<NaiveDate>,
}

#[derive(Default)]
struct Store {
    data: Option<(GeoView, i64, History)>,
}
fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Store::default()))
}

fn value(v: &serde_json::Value) -> Option<f64> {
    match v.as_str()?.trim() {
        "T" => Some(0.),
        "M" | "S" | "" => None,
        s => s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok(),
    }
}

fn parse_monthly(v: &serde_json::Value) -> BTreeMap<(i32, u32), [Option<f64>; ELEMS]> {
    let mut out = BTreeMap::new();
    for row in v.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
        let Some(row) = row.as_array() else { continue };
        let Some(date) = row.first().and_then(|d| d.as_str()) else { continue };
        let (Some(y), Some(m)) = (date.get(..4).and_then(|y| y.parse().ok()), date.get(5..7).and_then(|m| m.parse().ok())) else { continue };
        let mut vals = [None; ELEMS];
        for (i, slot) in vals.iter_mut().enumerate() {
            *slot = row.get(i + 1).and_then(value);
        }
        out.insert((y, m), vals);
    }
    out
}

fn parse_christmas(v: &serde_json::Value) -> Vec<(i32, f64)> {
    v.get("data")
        .and_then(|d| d.as_array())
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let row = row.as_array()?;
            let year = row.first()?.as_str()?.get(..4)?.parse().ok()?;
            Some((year, value(row.get(1)?)?))
        })
        .collect()
}

async fn fetch(home: GeoView) -> Option<History> {
    let (station, snow) = crate::acis::stations(home.lat, home.lon).await.ok()?;
    let asof = chrono::Local::now().date_naive().pred_opt()?;
    let elem = |name: &str, reduce: &str| serde_json::json!({ "name": name, "interval": "mly", "duration": "mly", "reduce": reduce, "maxmissing": 3 });
    let monthly = crate::acis::query(serde_json::json!({
        "sid": station.sid, "sdate": "por", "edate": asof.to_string(),
        "elems": [elem("maxt", "mean"), elem("mint", "mean"), elem("pcpn", "sum"), elem("snow", "sum"), elem("maxt", "cnt_ge_90")],
    }))
    .await
    .ok()?;
    let mut h = History { station: station.name.clone(), monthly: parse_monthly(&monthly), asof: Some(asof), ..History::default() };
    // Snow on the ground at Christmas: the snow station when there is one (longer snow records).
    let last_christmas = if (asof.month(), asof.day()) >= (12, 25) { asof.year() } else { asof.year() - 1 };
    let sid = snow.as_ref().map(|s| s.sid.clone()).unwrap_or(station.sid);
    if let Ok(v) = crate::acis::query(serde_json::json!({
        "sid": sid, "sdate": "1850-12-25", "edate": format!("{last_christmas}-12-25"),
        "elems": [{ "name": "snwd", "interval": [1, 0, 0] }],
    }))
    .await
    {
        h.christmas = parse_christmas(&v);
    }
    Some(h)
}

/// Refresh every 12 hours (monthly history barely changes).
pub(super) async fn refresh(home: GeoView) {
    let now = chrono::Utc::now().timestamp();
    let due = store().lock().is_ok_and(|s| match &s.data {
        Some((h, at, _)) => *h != home || now - at >= 12 * 3600,
        None => true,
    });
    if due {
        if let Some(h) = fetch(home).await {
            if let Ok(mut s) = store().lock() {
                s.data = Some((home, now, h));
            }
        }
    }
}

// ---------------------------------------------------------------- numbers

/// One period's value for every year that has it complete: [high, low, precip, snow, 90° days].
/// `months` lists (month, year offset from the period's year).
fn period_values(h: &History, months: &[(u32, i32)]) -> BTreeMap<i32, [Option<f64>; ELEMS]> {
    let years: std::collections::BTreeSet<i32> = h.monthly.keys().map(|k| k.0).collect();
    let mut out = BTreeMap::new();
    for y in years {
        let rows: Vec<&[Option<f64>; ELEMS]> = months.iter().filter_map(|(m, off)| h.monthly.get(&(y + off, *m))).collect();
        if rows.len() != months.len() {
            continue;
        }
        let mut vals = [None; ELEMS];
        for (i, slot) in vals.iter_mut().enumerate() {
            let col: Option<Vec<f64>> = rows.iter().map(|r| r[i]).collect();
            *slot = col.map(|c| if i < 2 { c.iter().sum::<f64>() / c.len() as f64 } else { c.iter().sum() });
        }
        out.insert(y, vals);
    }
    out
}

const WORDS: [(&str, &str, &str); ELEMS] = [
    ("Average high", "warmest", "coolest"),
    ("Average low", "warmest", "coldest"),
    ("Precipitation", "wettest", "driest"),
    ("Snowfall", "snowiest", "least snowy"),
    ("90° days", "most", "fewest"),
];

fn ordinal(n: usize) -> String {
    let s = match (n % 10, n % 100) {
        (1, x) if x != 11 => "st",
        (2, x) if x != 12 => "nd",
        (3, x) if x != 13 => "rd",
        _ => "th",
    };
    format!("{n}{s}")
}

fn show(i: usize, v: f64) -> String {
    match i {
        0 | 1 => format!("{v:.1}°F"),
        2 => format!("{v:.2} in"),
        3 => format!("{v:.1} in"),
        _ => format!("{v:.0}"),
    }
}

/// Value, difference from the 1991–2020 average and rank for one element of one period.
fn stat(all: &BTreeMap<i32, [Option<f64>; ELEMS]>, year: i32, i: usize) -> Option<(String, String, String)> {
    let v = all.get(&year)?[i]?;
    let normal: Vec<f64> = (1991..=2020).filter_map(|y| all.get(&y)?[i]).collect();
    if normal.len() < 20 {
        return None;
    }
    let avg = normal.iter().sum::<f64>() / normal.len() as f64;
    let values: Vec<f64> = all.values().filter_map(|r| r[i]).collect();
    let n = values.len();
    let high = v >= avg;
    let rank = 1 + values.iter().filter(|x| if high { **x > v + 1e-9 } else { **x < v - 1e-9 }).count();
    let d = v - avg;
    let diff = if show(i, d.abs()) == show(i, 0.) { "Same as average".to_string() } else { format!("{}{} vs average", if d >= 0. { "+" } else { "-" }, show(i, d.abs()).replace("°F", "°")) };
    let word = if high { WORDS[i].1 } else { WORDS[i].2 };
    // Snow and 90° days are zero most of the year: no rank for a zero against a zero average.
    let rank_text = if (i >= 3) && v == 0. && avg < 0.05 { "None on average".to_string() } else { format!("{} {word} of {n}", ordinal(rank)) };
    Some((show(i, v), diff, rank_text))
}

fn fields(card: Card, h: Option<&History>) -> Vec<(String, String)> {
    let missing = super::reference::MISSING.to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| out.push((k.to_string(), v));
    put("scope", h.map(|h| format!("{} • NOAA climate station", title_case(&h.station))).unwrap_or_else(|| missing.clone()));
    put("source", "Source: NOAA Regional Climate Centers (ACIS) • 1991–2020 averages computed from the station record".into());
    for i in 0..ELEMS {
        for f in ["value", "diff", "rank"] {
            put(&format!("s{i}.{f}"), String::new());
        }
    }
    for k in ["headline", "period", "big", "line1", "line2", "series", "highlight", "note"] {
        put(k, String::new());
    }
    let Some(h) = h else {
        put("headline", missing.clone());
        put("period", missing.clone());
        put("note", "Data not available yet. Nothing is estimated in its place.".into());
        return out;
    };
    let Some(asof) = h.asof else { return out };
    match card {
        Card::WhiteChristmas => {
            let n = h.christmas.len();
            let white: Vec<i32> = h.christmas.iter().filter(|(_, d)| *d >= 1.).map(|(y, _)| *y).collect();
            if n < 20 {
                put("headline", missing.clone());
                return out;
            }
            let pct = (white.len() as f64 / n as f64 * 100.).round();
            put("big", format!("{pct:.0}%"));
            put("headline", "chance of a white Christmas".into());
            put("period", format!("Dec 25 • {} years on record", n));
            put("line1", format!("{} of {n} Christmases had 1 inch or more of snow on the ground", white.len()));
            put(
                "line2",
                white.last().map(|y| format!("Last white Christmas: {y}")).unwrap_or_else(|| "No white Christmas on record".into()),
            );
            let recent: Vec<&(i32, f64)> = h.christmas.iter().rev().take(15).collect();
            put("series", recent.iter().rev().map(|(y, d)| format!("{y}:{d:.0}")).collect::<Vec<_>>().join(","));
            put("note", "White Christmas = at least 1 inch of snow on the ground on the morning of Dec 25 (NWS definition)".into());
        }
        Card::Month | Card::Season | Card::Year => {
            let (label, months, year): (String, Vec<(u32, i32)>, i32) = match card {
                Card::Month => {
                    let first = asof.with_day(1).unwrap_or(asof);
                    let last = first.pred_opt().unwrap_or(first);
                    (format!("{} {}", MONTHS[last.month0() as usize], last.year()), vec![(last.month(), 0)], last.year())
                }
                Card::Season => {
                    // Last complete meteorological season (Dec–Feb, Mar–May, Jun–Aug, Sep–Nov).
                    let m = asof.month();
                    let (start, year) = match m {
                        3..=5 => (12, asof.year() - 1),
                        6..=8 => (3, asof.year()),
                        9..=11 => (6, asof.year()),
                        12 => (9, asof.year()),
                        _ => (9, asof.year() - 1),
                    };
                    let names = [(12, "Winter"), (3, "Spring"), (6, "Summer"), (9, "Fall")];
                    let name = names.iter().find(|n| n.0 == start).map(|n| n.1).unwrap_or("");
                    let months: Vec<(u32, i32)> = (0..3).map(|i| {
                        let mm = (start - 1 + i) % 12 + 1;
                        (mm, if mm < start { 1 } else { 0 })
                    }).collect();
                    let label = if start == 12 { format!("{name} {}–{:02}", year, (year + 1) % 100) } else { format!("{name} {year}") };
                    (label, months, year)
                }
                _ => {
                    let year = asof.year() - 1;
                    (year.to_string(), (1..=12).map(|m| (m, 0)).collect(), year)
                }
            };
            let all = period_values(h, &months);
            let n = all.len();
            if !all.contains_key(&year) || n < 20 {
                put("headline", missing.clone());
                put("period", label);
                return out;
            }
            put("headline", label.clone());
            put("period", format!("{label} • {n} years on record"));
            for i in 0..ELEMS {
                if let Some((v, d, r)) = stat(&all, year, i) {
                    put(&format!("s{i}.value"), v);
                    put(&format!("s{i}.diff"), d);
                    put(&format!("s{i}.rank"), r);
                } else {
                    put(&format!("s{i}.value"), missing.clone());
                }
            }
            put("note", "Ranks among every complete year at this station • Averages 1991–2020".into());
        }
    }
    out
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) if w.len() > 2 || !w.chars().all(|x| x.is_ascii_uppercase()) => {
                    f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()
                }
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn bind(b: &mut Bindings, _settings: &Settings) {
    let h = store().lock().ok().and_then(|s| s.data.as_ref().map(|d| d.2.clone()));
    for (card, _) in CARDS {
        let p = prefix(card);
        for (k, v) in fields(card, h.as_ref()) {
            b.set(&format!("{p}.{k}"), &v);
        }
    }
}

// ---------------------------------------------------------------- layout

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let (card, format) = parse_key(key)?;
    let p = prefix(card);
    let t = |f: &str| format!("{{{{{p}.{f}}}}}");
    let title = match card {
        Card::WhiteChristmas => "White Christmas Odds",
        Card::Month => "Last Month in Review",
        Card::Season => "Last Season in Review",
        Card::Year => "The Year in Review",
    };
    let mut d = match format {
        None => super::reference::frame(title, "Climate", &t("period"), &t("source")),
        Some(portrait) => super::reference::social_frame(title, "Climate", &t("period"), &t("source"), portrait),
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 190., 1760., 930., false, false),
        Some(false) => (54., 196., 972., 960., true, false),
        Some(true) => (54., 240., 972., 1730., true, true),
    };
    let label = super::reference::label;
    let small = if social { 26. } else { 30. };
    label(&mut d, "Scope", (x, y0, w, 56.), &t("scope"), if social { 32. } else { 38. }, "$text", Align::Left);
    let note_h = if portrait { 60. } else { 44. };
    match card {
        Card::WhiteChristmas => {
            let (bh, big) = if portrait { (380., 220.) } else if social { (230., 130.) } else { (220., 150.) };
            let by = y0 + 76.;
            d.layers.push(crate::gfx::templates::panel("Odds panel", x, by, w, bh).with_anim(AnimKind::Pop, 0.15, 0.45));
            label(&mut d, "Odds", (x + 24., by + 16., w - 48., bh * 0.62), &t("big"), big, "$primary", Align::Center);
            label(&mut d, "Odds label", (x + 24., by + bh * 0.66, w - 48., bh * 0.28), &t("headline"), small * 1.3, "$text", Align::Center);
            let ly = by + bh + 18.;
            // 16:9 puts both lines on one row so the chart gets the height.
            let one_row = !social;
            label(&mut d, "Years line", (x, ly, if one_row { w * 0.68 } else { w }, 52.), &t("line1"), small, "$text", Align::Left);
            label(&mut d, "Last white Christmas", if one_row { (x + w * 0.68, ly, w * 0.32, 52.) } else { (x, ly + 56., w, 52.) }, &t("line2"), small, "$primary", if one_row { Align::Right } else { Align::Left });
            let cy = ly + if one_row { 66. } else { 124. };
            let ch = bottom - note_h - 60. - cy;
            d.layers.push(
                Layer::new(
                    "Christmas snow depth",
                    x,
                    cy,
                    w,
                    ch,
                    LayerKind::Chart {
                        chart: ChartKind::Bar,
                        series: t("series"),
                        series2: String::new(),
                        color: "$primary".into(),
                        color2: "#FFCC66".into(),
                        text_color: "$text".into(),
                        show_values: true,
                        min: Some(0.),
                        max: None,
                        unit: String::new(),
                        highlight: String::new(),
                        note: String::new(),
                    },
                )
                .with_anim(AnimKind::Fade, 0.3, 0.5),
            );
            label(&mut d, "Chart caption", (x, bottom - note_h - 52., w, 46.), "Snow on the ground Dec 25, last 15 years (inches)", small * 0.9, "$muted", Align::Left);
        }
        _ => {
            label(&mut d, "Period", (x, y0 + 66., w, 70.), &t("headline"), if social { 52. } else { 60. }, "$primary", Align::Left);
            let top = y0 + 150.;
            let avail = bottom - note_h - 16. - top;
            let names = ["AVERAGE HIGH", "AVERAGE LOW", "PRECIPITATION", "SNOWFALL", "90° DAYS"];
            // Five panels: 3 + 2 on 16:9 and square, stacked on portrait.
            for i in 0..ELEMS {
                let (px, py, pw, ph) = if portrait {
                    let ph = (avail - 4. * 14.) / 5.;
                    (x, top + i as f32 * (ph + 14.), w, ph)
                } else {
                    let ph = (avail - 16.) / 2.;
                    let (row, col, per) = if i < 3 { (0, i, 3) } else { (1, i - 3, 2) };
                    let pw = (w - 18. * (per - 1) as f32) / per as f32;
                    (x + col as f32 * (pw + 18.), top + row as f32 * (ph + 16.), pw, ph)
                };
                d.layers.push(crate::gfx::templates::panel(&format!("Stat {i}"), px, py, pw, ph).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.07, 0.4));
                let line = (ph - 24.) / 4.;
                label(&mut d, &format!("Stat heading {i}"), (px + 18., py + 10., pw - 36., line), names[i], small * 0.85, "$muted", Align::Left);
                label(&mut d, &format!("Stat value {i}"), (px + 18., py + 10. + line, pw - 36., line * 1.4), &t(&format!("s{i}.value")), if social { 44. } else { 52. }, "$text", Align::Left);
                label(&mut d, &format!("Stat diff {i}"), (px + 18., py + 14. + line * 2.4, pw - 36., line * 0.8), &t(&format!("s{i}.diff")), small * 0.85, "$primary", Align::Left);
                label(&mut d, &format!("Stat rank {i}"), (px + 18., py + 16. + line * 3.2, pw - 36., line * 0.8), &t(&format!("s{i}.rank")), small * 0.85, "$muted", Align::Left);
            }
        }
    }
    label(&mut d, "Note", (x, bottom - note_h, w, note_h), &t("note"), if social { 22. } else { 24. }, "$muted", Align::Left);
    d.template = Some(key.to_string());
    Some(d)
}

// ---------------------------------------------------------------- samples

fn sample_history() -> History {
    let mut h = History { station: "SAMPLE CLIMATE STATION".into(), asof: NaiveDate::from_ymd_opt(2026, 11, 27), ..History::default() };
    for y in 1950..=2026 {
        for m in 1..=12u32 {
            if (y, m) > (2026, 10) {
                continue;
            }
            let k = ((y * 31 + m as i32 * 7) % 17) as f64 / 17.;
            let season = ((m as f64 - 7.).abs() / 6.).min(1.);
            h.monthly.insert(
                (y, m),
                [
                    Some(88. - 50. * season + 6. * k),
                    Some(66. - 46. * season + 5. * k),
                    Some(2.5 + 3. * k),
                    Some(if (4..=10).contains(&m) { 0. } else { 6. * k * season }),
                    Some(if (6..=8).contains(&m) { (12. * k).round() } else { 0. }),
                ],
            );
        }
        if y < 2026 {
            h.christmas.push((y, if (y * 7) % 8 == 0 { 2. } else { 0. }));
        }
    }
    h
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    let Some((card, _)) = doc.template.as_deref().and_then(parse_key) else { return };
    let p = prefix(card);
    for (k, v) in fields(card, Some(&sample_history())) {
        let v = match k.as_str() {
            "scope" => "SAMPLE • Sample climate station".to_string(),
            "source" => "SAMPLE ONLY • Not for broadcast".to_string(),
            "note" => format!("SAMPLE • {v}"),
            _ => v,
        };
        doc.data_overrides.push((format!("{p}.{k}"), v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_build_inside_canvas_and_are_listed() {
        let keys = keys();
        assert_eq!(keys.len(), 12);
        for key in &keys {
            let doc = build(key).unwrap();
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing from TEMPLATES");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0. && l.x + l.w <= doc.width as f32 + 0.5 && l.y + l.h <= doc.height as f32 + 0.5, "{key}: {}", l.name);
            }
        }
        assert!(build("set_climate__nope").is_none());
    }

    #[test]
    fn recap_stats_and_white_christmas() {
        let h = sample_history();
        let f: BTreeMap<String, String> = fields(Card::Month, Some(&h)).into_iter().collect();
        assert_eq!(f["headline"], "October 2026");
        assert!(f["s0.rank"].contains(" of 77"), "{}", f["s0.rank"]);
        assert!(f["s0.value"].ends_with("°F"));
        let w: BTreeMap<String, String> = fields(Card::WhiteChristmas, Some(&h)).into_iter().collect();
        // Years where y*7 % 8 == 0: every 8th year from 1952 → 10 of 76.
        assert_eq!(w["big"], "13%");
        assert_eq!(w["line2"], "Last white Christmas: 2024");
        let s: BTreeMap<String, String> = fields(Card::Season, Some(&h)).into_iter().collect();
        assert_eq!(s["headline"], "Summer 2026");
        let y: BTreeMap<String, String> = fields(Card::Year, Some(&h)).into_iter().collect();
        assert_eq!(y["headline"], "2025");
        let none: BTreeMap<String, String> = fields(Card::Year, None).into_iter().collect();
        assert_eq!(none["headline"], super::super::reference::MISSING);
    }

    #[test]
    fn acis_rows_parse() {
        let v: serde_json::Value = serde_json::from_str(r#"{"data":[["2026-09","88.3","65.3","2.21","0.0","12"],["2026-10","77.6","M","T","0.0","0"]]}"#).unwrap();
        let m = parse_monthly(&v);
        assert_eq!(m[&(2026, 9)][2], Some(2.21));
        assert_eq!(m[&(2026, 10)][1], None);
        assert_eq!(m[&(2026, 10)][2], Some(0.));
        let c: serde_json::Value = serde_json::from_str(r#"{"data":[["2022-12-25","2"],["2023-12-25","M"],["2024-12-25","T"]]}"#).unwrap();
        assert_eq!(parse_christmas(&c), vec![(2022, 2.), (2024, 0.)]);
    }
}
