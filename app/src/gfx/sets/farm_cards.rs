//! Farm forecast cards (CWXB-57): spray windows from the NWS hourly forecast at home, and
//! livestock heat stress (temperature-humidity index) from the NOAA model grid at home.
//! 16:9, square and portrait. Everything comes from the station's home point.
use crate::{
    config::Settings,
    data::WxSnapshot,
    gfx::{
        bind::Bindings,
        chart::ChartKind,
        model::{AnimKind, GraphicDoc, Layer, LayerKind},
        text::Align,
    },
};
use chrono::{Local, TimeZone, Timelike};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Card {
    Spray,
    Livestock,
}
const CARDS: [(Card, &str); 2] = [(Card::Spray, "spray_window"), (Card::Livestock, "livestock_heat")];
const FORMATS: [(&str, Option<bool>); 3] = [("", None), ("_square", Some(false)), ("_portrait", Some(true))];
const ROWS: usize = 5;

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    CARDS.iter().flat_map(|(_, c)| FORMATS.iter().map(move |(f, _)| format!("set_farm__{c}{f}"))).collect()
}
fn parse_key(key: &str) -> Option<(Card, Option<bool>)> {
    let rest = key.strip_prefix("set_farm__")?;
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
    format!("set.farm.{}", CARDS.iter().find(|c| c.0 == card).map(|c| c.1).unwrap_or(""))
}

/// One forecast hour: start time, °F, % chance of rain, mph, daytime.
#[derive(Clone, Copy, Debug)]
struct Hour {
    t: i64,
    temp: f32,
    pop: f32,
    wind: f32,
    day: bool,
}

/// Good for spraying: daylight, 45–85°F, wind 3–10 mph (drift and inversion limits), under 20%
/// rain chance now and under 30% for the next 4 hours (rain-fast time).
fn sprayable(hours: &[Hour], i: usize) -> bool {
    let h = hours[i];
    h.day
        && (45. ..=85.).contains(&h.temp)
        && (3. ..=10.).contains(&h.wind)
        && h.pop < 20.
        && hours[i + 1..hours.len().min(i + 5)].iter().all(|n| n.pop < 30.)
}

/// Runs of at least two good hours in the next 48: (start, end, min wind, max wind, max pop).
fn spray_windows(hours: &[Hour]) -> Vec<(i64, i64, f32, f32, f32)> {
    let hours: Vec<Hour> = hours.iter().copied().take(48).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < hours.len() {
        if !sprayable(&hours, i) {
            i += 1;
            continue;
        }
        let start = i;
        while i < hours.len() && sprayable(&hours, i) {
            i += 1;
        }
        if i - start >= 2 {
            let run = &hours[start..i];
            let lo = run.iter().map(|h| h.wind).fold(f32::MAX, f32::min);
            let hi = run.iter().map(|h| h.wind).fold(0., f32::max);
            let pop = run.iter().map(|h| h.pop).fold(0., f32::max);
            out.push((run[0].t, run[run.len() - 1].t + 3600, lo, hi, pop));
        }
    }
    out
}

/// Temperature-humidity index (°F form) and the Livestock Weather Safety Index category.
fn thi(temp_f: f32, rh: f32) -> f32 {
    temp_f - (0.55 - 0.0055 * rh) * (temp_f - 58.)
}
fn thi_category(v: f32) -> &'static str {
    if v >= 84. {
        "Emergency"
    } else if v >= 79. {
        "Danger"
    } else if v >= 75. {
        "Alert"
    } else {
        "Normal"
    }
}

fn hour_text(t: i64) -> String {
    Local.timestamp_opt(t, 0).single().map(|d| d.format("%a %-I %p").to_string()).unwrap_or_default()
}

fn fields(card: Card, data: &WxSnapshot, settings: &Settings) -> Vec<(String, String)> {
    let missing = super::reference::MISSING.to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| out.push((k.to_string(), v));
    for i in 0..ROWS {
        put(&format!("r{i}.when"), String::new());
        put(&format!("r{i}.detail"), String::new());
    }
    put("series", String::new());
    put("scope", if settings.home_label.is_empty() { "Home".into() } else { settings.home_label.clone() });
    match card {
        Card::Spray => {
            put("source", "Source: NWS hourly forecast for home".into());
            put("note", "Daylight, 45–85°F, wind 3–10 mph, under 20% rain chance and dry for 4 hours after. Always follow the product label.".into());
            let hours: Vec<Hour> = data
                .home_hourly
                .iter()
                .filter(|h| h.t + 3600 > chrono::Utc::now().timestamp())
                .map(|h| Hour { t: h.t, temp: h.temp, pop: h.pop, wind: h.wind_mph, day: h.is_day })
                .collect();
            if hours.len() < 12 {
                put("headline", missing.clone());
                put("period", missing);
                return out;
            }
            let windows = spray_windows(&hours);
            put("period", format!("Next 48 hours from {}", hour_text(hours[0].t)));
            put(
                "headline",
                match windows.len() {
                    0 => "No good spray windows in the next 48 hours".into(),
                    1 => "1 spray window in the next 48 hours".into(),
                    n => format!("{n} spray windows in the next 48 hours"),
                },
            );
            for (i, (a, b, lo, hi, pop)) in windows.iter().take(ROWS).enumerate() {
                let end = Local.timestamp_opt(*b, 0).single().map(|d| d.format("%-I %p").to_string()).unwrap_or_default();
                put(&format!("r{i}.when"), format!("{} – {end}", hour_text(*a)));
                put(&format!("r{i}.detail"), format!("Wind {lo:.0}–{hi:.0} mph • Rain chance {pop:.0}% or less"));
            }
            put("series", hours.iter().take(48).map(|h| format!("{}:{:.0}", Local.timestamp_opt(h.t, 0).single().map(|d| d.format("%-I%P").to_string()).unwrap_or_default(), h.wind)).collect::<Vec<_>>().join(","));
        }
        Card::Livestock => {
            put("source", "Source: NOAA model grid at home (temperature and humidity)".into());
            put("note", "Temperature-humidity index: under 75 normal, 75–78 alert, 79–83 danger, 84+ emergency (Livestock Weather Safety Index)".into());
            let Some(g) = data.grid.as_ref() else {
                put("headline", missing.clone());
                put("period", missing);
                return out;
            };
            let (lat, lon) = (settings.home.lat, settings.home.lon);
            let now = chrono::Utc::now().timestamp();
            // Peak THI for each local day in the grid.
            let mut days: Vec<(chrono::NaiveDate, f32, i64)> = Vec::new();
            for (i, t) in g.times.iter().enumerate() {
                if *t + 3600 < now {
                    continue;
                }
                let (Some(temp), Some(rh)) = (g.sample(crate::grid::Var::Temp, i as f32, lat, lon), g.sample(crate::grid::Var::Rh, i as f32, lat, lon)) else { continue };
                if !temp.is_finite() || !rh.is_finite() {
                    continue;
                }
                let v = thi(temp, rh);
                let Some(d) = Local.timestamp_opt(*t, 0).single() else { continue };
                match days.iter_mut().find(|x| x.0 == d.date_naive()) {
                    Some(day) if v > day.1 => {
                        day.1 = v;
                        day.2 = *t;
                    }
                    Some(_) => {}
                    None => days.push((d.date_naive(), v, *t)),
                }
            }
            if days.is_empty() {
                put("headline", missing.clone());
                put("period", missing);
                return out;
            }
            let worst = days.iter().map(|d| d.1).fold(f32::MIN, f32::max);
            put("period", format!("Next {} days • NOAA {} model", days.len().min(ROWS), g.model.label()));
            put("headline", format!("Highest stress: {} ({worst:.0})", thi_category(worst)));
            for (i, (date, v, t)) in days.iter().take(ROWS).enumerate() {
                let hour = Local.timestamp_opt(*t, 0).single().map(|d| d.hour()).unwrap_or(0);
                let hour = chrono::NaiveTime::from_hms_opt(hour, 0, 0).map(|h| h.format("%-I %p").to_string()).unwrap_or_default();
                put(&format!("r{i}.when"), date.format("%A").to_string());
                put(&format!("r{i}.detail"), format!("{} • THI {v:.0} around {hour}", thi_category(*v)));
            }
            put("series", days.iter().take(7).map(|(d, v, _)| format!("{}:{v:.0}", d.format("%a"))).collect::<Vec<_>>().join(","));
        }
    }
    out
}

pub(super) fn bind(b: &mut Bindings, data: &WxSnapshot, settings: &Settings) {
    for (card, _) in CARDS {
        let p = prefix(card);
        for (k, v) in fields(card, data, settings) {
            b.set(&format!("{p}.{k}"), &v);
        }
    }
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let (card, format) = parse_key(key)?;
    let p = prefix(card);
    let t = |f: &str| format!("{{{{{p}.{f}}}}}");
    let title = if card == Card::Spray { "Spray Window Forecast" } else { "Livestock Heat Stress" };
    let mut d = match format {
        None => super::reference::frame(title, "Agriculture", &t("period"), &t("source")),
        Some(portrait) => super::reference::social_frame(title, "Agriculture", &t("period"), &t("source"), portrait),
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 190., 1760., 930., false, false),
        Some(false) => (54., 196., 972., 960., true, false),
        Some(true) => (54., 240., 972., 1730., true, true),
    };
    let label = super::reference::label;
    let small = if social { 26. } else { 30. };
    let note_h = if portrait { 90. } else if social { 70. } else { 50. };
    label(&mut d, "Scope", (x, y0, w, 56.), &t("scope"), if social { 32. } else { 38. }, "$text", Align::Left);
    label(&mut d, "Headline", (x, y0 + 62., w, 64.), &t("headline"), if social { 36. } else { 44. }, "$primary", Align::Left);
    // Rows on the left (16:9) or on top (social), chart in the rest.
    let rows_top = y0 + 140.;
    let (rx, rw, row_h) = if social { (x, w, if portrait { 120. } else { 74. }) } else { (x, w * 0.5 - 12., 94.) };
    for i in 0..ROWS {
        let ry = rows_top + i as f32 * (row_h + 10.);
        d.layers.push(crate::gfx::templates::panel(&format!("Row {i}"), rx, ry, rw, row_h).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.06, 0.4));
        label(&mut d, &format!("Row when {i}"), (rx + 18., ry + 6., rw - 36., row_h * 0.5), &t(&format!("r{i}.when")), small * 1.05, "$text", Align::Left);
        label(&mut d, &format!("Row detail {i}"), (rx + 18., ry + row_h * 0.5, rw - 36., row_h * 0.45), &t(&format!("r{i}.detail")), small * 0.8, "$muted", Align::Left);
    }
    let (cx, cy, cw, ch) = if social {
        let cy = rows_top + ROWS as f32 * (row_h + 10.) + 10.;
        (x, cy, w, bottom - note_h - 50. - cy)
    } else {
        (x + w * 0.5 + 12., rows_top, w * 0.5 - 12., bottom - note_h - 50. - rows_top)
    };
    if ch > 120. {
        d.layers.push(
            Layer::new(
                "Forecast chart",
                cx,
                cy,
                cw,
                ch,
                LayerKind::Chart {
                    chart: if card == Card::Spray { ChartKind::Line } else { ChartKind::Bar },
                    series: t("series"),
                    series2: String::new(),
                    color: "$primary".into(),
                    color2: "#FFCC66".into(),
                    text_color: "$text".into(),
                    show_values: card == Card::Livestock,
                    min: Some(if card == Card::Spray { 0. } else { 50. }),
                    max: None,
                    unit: String::new(),
                    highlight: String::new(),
                    note: String::new(),
                },
            )
            .with_anim(AnimKind::Fade, 0.3, 0.5),
        );
        label(
            &mut d,
            "Chart caption",
            (cx, cy + ch + 6., cw, 40.),
            if card == Card::Spray { "Wind speed by hour (mph)" } else { "Peak temperature-humidity index by day" },
            small * 0.8,
            "$muted",
            Align::Left,
        );
    }
    label(&mut d, "Note", (x, bottom - note_h, w, note_h), &t("note"), if social { 21. } else { 24. }, "$muted", Align::Left);
    d.template = Some(key.to_string());
    Some(d)
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    let Some((card, _)) = doc.template.as_deref().and_then(parse_key) else { return };
    let p = prefix(card);
    let rows: [(&str, &str); ROWS] = if card == Card::Spray {
        [
            ("Sat 9 AM – 1 PM", "Wind 4–8 mph • Rain chance 10% or less"),
            ("Sat 4 PM – 6 PM", "Wind 3–6 mph • Rain chance 10% or less"),
            ("Sun 10 AM – 3 PM", "Wind 5–9 mph • Rain chance 15% or less"),
            ("", ""),
            ("", ""),
        ]
    } else {
        [
            ("Saturday", "Alert • THI 77 around 4 PM"),
            ("Sunday", "Danger • THI 80 around 3 PM"),
            ("Monday", "Danger • THI 81 around 4 PM"),
            ("Tuesday", "Alert • THI 76 around 3 PM"),
            ("Wednesday", "Normal • THI 72 around 2 PM"),
        ]
    };
    let mut push = |k: &str, v: String| doc.data_overrides.push((format!("{p}.{k}"), v));
    for (i, (when, detail)) in rows.iter().enumerate() {
        push(&format!("r{i}.when"), when.to_string());
        push(&format!("r{i}.detail"), detail.to_string());
    }
    push("scope", "SAMPLE • Sample County".into());
    push("source", "SAMPLE ONLY • Not for broadcast".into());
    push("period", "SAMPLE • Next 48 hours".into());
    if card == Card::Spray {
        push("headline", "3 spray windows in the next 48 hours".into());
        push("series", (0..48).map(|i| format!("{}:{}", i, 4 + (i * 7 % 9))).collect::<Vec<_>>().join(","));
        push("note", "SAMPLE • Daylight, 45–85°F, wind 3–10 mph, under 20% rain chance and dry for 4 hours after".into());
    } else {
        push("headline", "Highest stress: Danger (81)".into());
        push("series", "Sat:77,Sun:80,Mon:81,Tue:76,Wed:72".into());
        push("note", "SAMPLE • THI under 75 normal, 75–78 alert, 79–83 danger, 84+ emergency".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(i: i64, temp: f32, pop: f32, wind: f32) -> Hour {
        Hour { t: 1_800_000_000 + i * 3600, temp, pop, wind, day: true }
    }

    #[test]
    fn spray_windows_need_two_calm_dry_hours() {
        let mut hours: Vec<Hour> = (0..10).map(|i| h(i, 70., 5., 6.)).collect();
        hours[3].wind = 14.; // too windy breaks the run
        hours[8].pop = 60.; // rain coming makes the hours before it unsafe
        let w = spray_windows(&hours);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(w[0].0, hours[0].t);
        assert_eq!(w[0].1, hours[3].t);
        assert!(spray_windows(&[h(0, 95., 0., 5.), h(1, 95., 0., 5.)]).is_empty());
    }

    #[test]
    fn thi_matches_published_categories() {
        // 90°F at 50% RH ≈ 81 (danger); 80°F at 40% ≈ 74 (normal).
        assert_eq!(thi_category(thi(90., 50.)), "Danger");
        assert_eq!(thi_category(thi(80., 40.)), "Normal");
        assert_eq!(thi_category(thi(100., 60.)), "Emergency");
    }

    #[test]
    fn keys_build_inside_canvas_and_are_listed() {
        for key in keys() {
            let doc = build(&key).unwrap();
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0. && l.x + l.w <= doc.width as f32 + 0.5 && l.y + l.h <= doc.height as f32 + 0.5, "{key}: {}", l.name);
            }
        }
        let missing: std::collections::BTreeMap<String, String> = fields(Card::Spray, &WxSnapshot::default(), &Settings::default()).into_iter().collect();
        assert_eq!(missing["headline"], super::super::reference::MISSING);
    }
}
