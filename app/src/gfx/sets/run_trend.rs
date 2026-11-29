//! Run-to-run trend (CWXB-168): each time a new model run arrives, tomorrow's snowfall,
//! rainfall and high at home are recorded (config folder, run-trend.json, last 60 entries), and
//! the card shows how the last runs changed them: trending up, down or steady.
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
use chrono::{Duration, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

const KEYS: [(&str, Option<bool>); 3] = [("set_run_trend", None), ("set_run_trend__square", Some(false)), ("set_run_trend__portrait", Some(true))];
const RUNS: usize = 6;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Entry {
    model: String,
    /// First valid time of the run (Unix seconds), the run's identity.
    run: i64,
    /// The day the values are for (local date, YYYY-MM-DD).
    target: String,
    snow: f32,
    rain: f32,
    high: f32,
}

fn store() -> &'static Mutex<Option<Vec<Entry>>> {
    static S: OnceLock<Mutex<Option<Vec<Entry>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}
fn path() -> std::path::PathBuf {
    crate::config::config_dir().join("run-trend.json")
}

/// Tomorrow at home from this grid: (snow in, rain in, high °F).
fn tomorrow(g: &crate::grid::WxGrid, lat: f64, lon: f64, day: NaiveDate) -> Option<(f32, f32, f32)> {
    use crate::grid::Var;
    let start = Local.from_local_datetime(&day.and_hms_opt(0, 0, 0)?).earliest()?.timestamp();
    let end = start + 86400;
    let tf = |t: i64| -> Option<f32> {
        let times = &g.times;
        if times.is_empty() || t < times[0] || t > *times.last()? {
            return None;
        }
        let i = times.partition_point(|x| *x <= t).saturating_sub(1).min(times.len() - 1);
        let next = times.get(i + 1).copied().unwrap_or(times[i] + 3600);
        Some(i as f32 + ((t - times[i]) as f32 / (next - times[i]).max(1) as f32).clamp(0., 1.))
    };
    let (a, b) = (tf(start)?, tf(end)?);
    let acc = |v: Var| Some((g.sample(v, b, lat, lon)? - g.sample(v, a, lat, lon)?).max(0.));
    let mut high = f32::MIN;
    let mut t = start;
    while t <= end {
        if let Some(v) = tf(t).and_then(|x| g.sample(Var::Temp, x, lat, lon)) {
            high = high.max(v);
        }
        t += 3600;
    }
    (high > f32::MIN).then_some(())?;
    Some((acc(Var::SnowAcc)?, acc(Var::RainAcc)?, high))
}

/// Record this run once; returns the entries for the current model and tomorrow, oldest first.
fn record(data: &WxSnapshot, settings: &Settings) -> Vec<Entry> {
    let Ok(mut s) = store().lock() else { return Vec::new() };
    if s.is_none() {
        *s = Some(std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    }
    let list = s.as_mut().expect("loaded above");
    let day = Local::now().date_naive() + Duration::days(1);
    let target = day.to_string();
    let Some(g) = data.grid.as_ref() else { return Vec::new() };
    let model = g.model.label().to_string();
    if let Some(&run) = g.times.first() {
        if !list.iter().any(|e| e.model == model && e.run == run && e.target == target) {
            if let Some((snow, rain, high)) = tomorrow(g, settings.home.lat, settings.home.lon, day) {
                list.push(Entry { model: model.clone(), run, target: target.clone(), snow, rain, high });
                if list.len() > 60 {
                    let extra = list.len() - 60;
                    list.drain(..extra);
                }
                if let Ok(json) = serde_json::to_vec(&*list) {
                    let _ = std::fs::write(path(), json);
                }
            }
        }
    }
    let mut mine: Vec<Entry> = list.iter().filter(|e| e.model == model && e.target == target).cloned().collect();
    mine.sort_by_key(|e| e.run);
    let n = mine.len();
    mine.split_off(n.saturating_sub(RUNS))
}

fn run_label(run: i64) -> String {
    chrono::DateTime::from_timestamp(run, 0).map(|d| d.format("%a %HZ").to_string()).unwrap_or_default()
}

/// (latest, trend sentence, chart series) for one metric.
fn metric(entries: &[Entry], pick: fn(&Entry) -> f32, unit: &str, digits: usize, steady: f32) -> (String, String, String) {
    let fmt = |v: f32| format!("{v:.digits$}{unit}");
    let Some(last) = entries.last() else { return (String::new(), String::new(), String::new()) };
    let first = &entries[0];
    let d = pick(last) - pick(first);
    let n = entries.len();
    let trend = if n < 2 {
        "First run recorded; the trend starts with the next run".to_string()
    } else if d.abs() < steady {
        format!("Steady over the last {n} runs")
    } else if d > 0. {
        format!("Trending up: {} more than {n} runs ago", fmt(d))
    } else {
        format!("Trending down: {} less than {n} runs ago", fmt(-d))
    };
    let series = entries.iter().map(|e| format!("{}:{:.2}", run_label(e.run), pick(e))).collect::<Vec<_>>().join(",");
    (fmt(pick(last)), trend, series)
}

pub(super) fn bind(b: &mut Bindings, data: &WxSnapshot, settings: &Settings) {
    let entries = record(data, settings);
    let model = data.grid.as_ref().map(|g| g.model.label()).unwrap_or("");
    let day = (Local::now().date_naive() + Duration::days(1)).format("%A").to_string();
    b.set("set.runtrend.period", &if entries.is_empty() { super::reference::MISSING.to_string() } else { format!("{day} at home • last {} {model} runs", entries.len()) });
    b.set("set.runtrend.source", &format!("Source: NOAA {model} model runs, recorded as they arrive"));
    let rows: [(&str, fn(&Entry) -> f32, &str, usize, f32); 3] = [
        ("snow", |e| e.snow, " in", 1, 0.2),
        ("rain", |e| e.rain, " in", 2, 0.05),
        ("high", |e| e.high, "°", 0, 1.5),
    ];
    for (k, pick, unit, digits, steady) in rows {
        let (v, t, s) = metric(&entries, pick, unit, digits, steady);
        b.set(&format!("set.runtrend.{k}.value"), if v.is_empty() { super::reference::MISSING } else { v.as_str() });
        b.set(&format!("set.runtrend.{k}.trend"), &t);
        b.set(&format!("set.runtrend.{k}.series"), &s);
    }
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let &(_, format) = KEYS.iter().find(|k| k.0 == key)?;
    let mut d = match format {
        None => super::reference::frame("Run-to-Run Trend", "Model output maps", "{{set.runtrend.period}}", "{{set.runtrend.source}}"),
        Some(portrait) => super::reference::social_frame("Run-to-Run Trend", "Model output maps", "{{set.runtrend.period}}", "{{set.runtrend.source}}", portrait),
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 196., 1760., 950., false, false),
        Some(false) => (54., 200., 972., 960., true, false),
        Some(true) => (54., 250., 972., 1730., true, true),
    };
    let label = super::reference::label;
    let gap = 16.;
    let h = (bottom - y0 - 2. * gap) / 3.;
    for (i, (k, name)) in [("snow", "SNOW TOMORROW"), ("rain", "RAIN TOMORROW"), ("high", "HIGH TOMORROW")].iter().enumerate() {
        let y = y0 + i as f32 * (h + gap);
        d.layers.push(crate::gfx::templates::panel(&format!("Row {i}"), x, y, w, h).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.1, 0.4));
        let text_w = if portrait { w - 40. } else if social { w * 0.45 } else { w * 0.4 };
        let small = if social { 24. } else { 28. };
        label(&mut d, &format!("Name {i}"), (x + 20., y + 10., text_w, 40.), name, small, "$muted", Align::Left);
        label(&mut d, &format!("Value {i}"), (x + 20., y + 50., text_w, if portrait { 80. } else { h * 0.38 }), &format!("{{{{set.runtrend.{k}.value}}}}"), if social { 56. } else { 72. }, "$text", Align::Left);
        let (ty, th) = if portrait { (y + 136., 70.) } else { (y + 50. + h * 0.4, h * 0.5 - 60.) };
        label(&mut d, &format!("Trend {i}"), (x + 20., ty, text_w, th.max(36.)), &format!("{{{{set.runtrend.{k}.trend}}}}"), small * 0.9, "$primary", Align::Left);
        let (cx, cy, cw, ch) = if portrait { (x + 20., y + 210., w - 40., h - 224.) } else { (x + text_w + 40., y + 34., w - text_w - 60., h - 46.) };
        if ch > 60. {
            d.layers.push(
                Layer::new(
                    &format!("Trend chart {i}"),
                    cx,
                    cy,
                    cw,
                    ch,
                    LayerKind::Chart {
                        chart: ChartKind::Line,
                        series: format!("{{{{set.runtrend.{k}.series}}}}"),
                        series2: String::new(),
                        color: "$primary".into(),
                        color2: "#FFCC66".into(),
                        text_color: "$text".into(),
                        show_values: true,
                        min: if *k == "high" { None } else { Some(0.) },
                        max: None,
                        unit: String::new(),
                        highlight: String::new(),
                        note: String::new(),
                    },
                )
                .with_anim(AnimKind::Fade, 0.35, 0.5),
            );
        }
    }
    d.template = Some(key.to_string());
    Some(d)
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    if !doc.template.as_deref().is_some_and(|k| k.starts_with("set_run_trend")) {
        return;
    }
    for (k, v) in [
        ("set.runtrend.period", "SAMPLE • Sunday at home • last 5 GFS runs"),
        ("set.runtrend.source", "SAMPLE ONLY • Not for broadcast"),
        ("set.runtrend.snow.value", "3.4 in"),
        ("set.runtrend.snow.trend", "Trending up: 1.3 in more than 5 runs ago"),
        ("set.runtrend.snow.series", "Fri 12Z:2.1,Fri 18Z:2.6,Sat 00Z:2.4,Sat 06Z:3.0,Sat 12Z:3.4"),
        ("set.runtrend.rain.value", "0.12 in"),
        ("set.runtrend.rain.trend", "Steady over the last 5 runs"),
        ("set.runtrend.rain.series", "Fri 12Z:0.10,Fri 18Z:0.12,Sat 00Z:0.11,Sat 06Z:0.12,Sat 12Z:0.12"),
        ("set.runtrend.high.value", "29°"),
        ("set.runtrend.high.trend", "Trending down: 4° less than 5 runs ago"),
        ("set.runtrend.high.series", "Fri 12Z:33,Fri 18Z:32,Sat 00Z:31,Sat 06Z:30,Sat 12Z:29"),
    ] {
        doc.data_overrides.push((k.into(), v.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(run: i64, snow: f32) -> Entry {
        Entry { model: "GFS".into(), run, target: "2026-11-29".into(), snow, rain: 0.1, high: 30. }
    }

    #[test]
    fn trend_words() {
        let up = [e(0, 1.0), e(21600, 1.5), e(43200, 2.0)];
        let (v, t, s) = metric(&up, |x| x.snow, " in", 1, 0.2);
        assert_eq!(v, "2.0 in");
        assert_eq!(t, "Trending up: 1.0 in more than 3 runs ago");
        assert_eq!(s.split(',').count(), 3);
        let (_, t, _) = metric(&up, |x| x.high, "°", 0, 1.5);
        assert_eq!(t, "Steady over the last 3 runs");
        let (_, t, _) = metric(&up[..1], |x| x.snow, " in", 1, 0.2);
        assert!(t.starts_with("First run recorded"));
    }

    #[test]
    fn keys_build_inside_canvas_and_are_listed() {
        for (key, _) in KEYS {
            let doc = build(key).unwrap();
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0. && l.x + l.w <= doc.width as f32 + 0.5 && l.y + l.h <= doc.height as f32 + 0.5, "{key}: {}", l.name);
            }
        }
    }
}
