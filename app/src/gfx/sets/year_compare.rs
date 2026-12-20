//! Year comparisons (CWXB-113): this year against every other year on record, in six styles
//! (year-to-date chart, top 10 years, on-pace-for, record card, similar years, month by month),
//! each in 16:9, square and portrait.
//!
//! Topics and sources:
//! - Tornadoes (state and national): complete years from the SPC tornado archive
//!   (`tornado_history::records`), this year from preliminary NWS Local Storm Reports (IEM
//!   `lsr.py?type=TORNADO`), filtered so reports along one track count once.
//! - Rain, snow and 90° days (home climate station): NOAA RCC-ACIS. Each past year's value is
//!   taken through the same calendar date (`interval [1,0,0]`, `duration ytd/std`), so the
//!   comparison is fair on any day of the year. Snow runs by season (July 1 to June 30).
//!
//! Everything is built from the station's home point and settings, never fixed places, so
//! the same graphics work for any region (OpenWX).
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
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Topic {
    Tornado,
    Rain,
    Snow,
    Heat,
    Gdd,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Style {
    Ytd,
    Top10,
    Pace,
    Record,
    Analog,
    Monthly,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scope {
    State,
    National,
    Station,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fmt {
    Wide,
    Square,
    Portrait,
}

const TOPICS: [(Topic, &str); 5] = [
    (Topic::Tornado, "tornado"),
    (Topic::Rain, "rain"),
    (Topic::Snow, "snow"),
    (Topic::Heat, "heat90"),
    (Topic::Gdd, "gdd"),
];
const STYLES: [(Style, &str); 6] = [
    (Style::Ytd, "ytd"),
    (Style::Top10, "top10"),
    (Style::Pace, "pace"),
    (Style::Record, "record"),
    (Style::Analog, "analog"),
    (Style::Monthly, "monthly"),
];
const SCOPES: [(Scope, &str); 3] = [
    (Scope::State, "state"),
    (Scope::National, "national"),
    (Scope::Station, "local"),
];
#[cfg_attr(not(test), allow(dead_code))]
const FMTS: [(Fmt, &str); 3] = [(Fmt::Wide, ""), (Fmt::Square, "_square"), (Fmt::Portrait, "_portrait")];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn scopes(topic: Topic) -> &'static [Scope] {
    match topic {
        Topic::Tornado => &[Scope::State, Scope::National],
        _ => &[Scope::Station],
    }
}
fn name<T: PartialEq + Copy>(table: &[(T, &'static str)], v: T) -> &'static str {
    table.iter().find(|x| x.0 == v).map(|x| x.1).unwrap_or("")
}

/// Every template key this module owns: set_yearcmp__<topic>_<style>_<scope>[_square|_portrait].
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    let mut out = Vec::new();
    for (topic, t) in TOPICS {
        for (_, s) in STYLES {
            for scope in scopes(topic) {
                for (_, f) in FMTS {
                    out.push(format!("set_yearcmp__{t}_{s}_{}{f}", name(&SCOPES, *scope)));
                }
            }
        }
    }
    out
}
fn parse_key(key: &str) -> Option<(Topic, Style, Scope, Fmt)> {
    let rest = key.strip_prefix("set_yearcmp__")?;
    let (rest, fmt) = if let Some(r) = rest.strip_suffix("_square") {
        (r, Fmt::Square)
    } else if let Some(r) = rest.strip_suffix("_portrait") {
        (r, Fmt::Portrait)
    } else {
        (rest, Fmt::Wide)
    };
    let mut parts = rest.split('_');
    let (t, s, sc) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let topic = TOPICS.iter().find(|x| x.1 == t)?.0;
    let style = STYLES.iter().find(|x| x.1 == s)?.0;
    let scope = SCOPES.iter().find(|x| x.1 == sc)?.0;
    scopes(topic).contains(&scope).then_some((topic, style, scope, fmt))
}
fn prefix(topic: Topic, scope: Scope) -> String {
    format!("set.yearcmp.{}.{}", name(&TOPICS, topic), name(&SCOPES, scope))
}

fn noun(topic: Topic) -> &'static str {
    match topic {
        Topic::Tornado => "Tornadoes",
        Topic::Rain => "Rainfall",
        Topic::Snow => "Snowfall",
        Topic::Heat => "90° Days",
        Topic::Gdd => "Growing Degree Days",
    }
}
fn title(topic: Topic, style: Style) -> String {
    let n = noun(topic);
    match style {
        Style::Ytd => format!("{n} Year to Date"),
        Style::Top10 => format!("Top 10 Years: {n}"),
        Style::Pace => format!("{n}: On Pace For"),
        Style::Record => format!("{n} vs the Record"),
        Style::Analog => format!("Years Like This One: {n}"),
        Style::Monthly => format!("{n} Month by Month"),
    }
}
/// Value with its unit, for text.
fn show(topic: Topic, v: f64) -> String {
    match topic {
        Topic::Tornado => format!("{v:.0}"),
        Topic::Rain => format!("{v:.2} in"),
        Topic::Snow => format!("{v:.1} in"),
        Topic::Heat => format!("{v:.0} days"),
        Topic::Gdd => format!("{v:.0} GDD"),
    }
}
/// Bare number for chart series.
fn num(topic: Topic, v: f64) -> String {
    match topic {
        Topic::Rain => format!("{v:.2}"),
        Topic::Snow => format!("{v:.1}"),
        _ => format!("{v:.0}"),
    }
}
/// Snow is compared by season (July to June); `year` is the season's first year.
fn year_label(topic: Topic, year: i32) -> String {
    if topic == Topic::Snow {
        format!("{year}–{:02}", (year + 1).rem_euclid(100))
    } else {
        year.to_string()
    }
}
fn start_month(topic: Topic) -> u32 {
    if topic == Topic::Snow { 7 } else { 1 }
}
/// Month names in display order (Jan.. or Jul.. for snow seasons).
fn month_order(topic: Topic) -> Vec<&'static str> {
    let s = start_month(topic) as usize - 1;
    (0..12).map(|i| MONTHS[(s + i) % 12]).collect()
}

/// One topic's numbers, ready to compare. All years in `ytd`/`totals` are complete past years.
#[derive(Clone, Debug, Default, PartialEq)]
struct Series {
    /// Past years' value through the same calendar date.
    ytd: Vec<(i32, f64)>,
    /// Past years' full-year (or full-season) totals.
    totals: Vec<(i32, f64)>,
    this_year: i32,
    this_ytd: f64,
    /// This year's months so far, in display order (the last one is partial).
    months: Vec<f64>,
    /// 1991–2020 monthly averages in display order.
    normals: Vec<f64>,
    asof: Option<NaiveDate>,
    scope: String,
    source: String,
    note: String,
}

fn mean_normal(values: &[(i32, f64)]) -> Option<f64> {
    let normal: Vec<f64> = values.iter().filter(|(y, _)| (1991..=2020).contains(y)).map(|x| x.1).collect();
    let pick: Vec<f64> = if normal.len() >= 20 { normal } else { values.iter().map(|x| x.1).collect() };
    (!pick.is_empty()).then(|| pick.iter().sum::<f64>() / pick.len() as f64)
}

/// 1 + the number of entries strictly above `v` (ties share a rank).
fn rank(values: &[(i32, f64)], v: f64) -> usize {
    1 + values.iter().filter(|x| x.1 > v + 1e-9).count()
}

/// Every binding for one topic/scope. Missing data leaves every field at "not available".
fn fields(topic: Topic, s: Option<&Series>) -> Vec<(String, String)> {
    let missing = super::reference::MISSING.to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| out.push((k.to_string(), v));
    let Some(s) = s.filter(|s| s.ytd.len() >= 10 && s.asof.is_some() && s.normals.len() == 12) else {
        for k in [
            "this", "thisyear", "avg", "diff", "rank", "record", "recordyear", "recordtotal", "pace", "pacerank",
            "rest", "status", "statusline", "recordline", "recordbox", "period", "asof",
        ] {
            put(k, missing.clone());
        }
        put("ranktext", missing.clone());
        for k in ["ytd.series", "ytd.series2", "month.series", "month.series2", "top.series", "highlight", "legend", "legend2"] {
            put(k, String::new());
        }
        put("note", "Data not available yet. Nothing is estimated in its place.".into());
        for i in 0..3 {
            for f in ["year", "ytd", "total", "diff"] {
                put(&format!("analog{i}.{f}"), String::new());
            }
        }
        for i in 0..10 {
            put(&format!("top{i}.year"), String::new());
            put(&format!("top{i}.value"), String::new());
        }
        put("scope", s.map(|s| s.scope.clone()).unwrap_or_else(|| missing.clone()));
        put("source", s.map(|s| s.source.clone()).unwrap_or_default());
        return out;
    };
    let asof = s.asof.unwrap_or_default();
    let start = NaiveDate::from_ymd_opt(
        if topic == Topic::Snow && asof.month() < 7 { asof.year() - 1 } else { asof.year() },
        start_month(topic),
        1,
    )
    .unwrap_or(asof);
    let asof_text = asof.format("%b %-d").to_string();
    put("asof", asof_text.clone());
    put("period", format!("{} – {} • {} years on record", start.format("%b %-d"), asof_text, s.ytd.len() + 1));
    put("scope", s.scope.clone());
    put("source", s.source.clone());
    put("this", show(topic, s.this_ytd));
    put("thisyear", year_label(topic, s.this_year));
    let avg = mean_normal(&s.ytd).unwrap_or(0.);
    put("avg", show(topic, avg));
    let diff = s.this_ytd - avg;
    put(
        "diff",
        if show(topic, diff.abs()) == show(topic, 0.) { "Same as average".to_string() } else { format!("{}{} vs average", if diff >= 0. { "+" } else { "-" }, show(topic, diff.abs())) },
    );
    let n = s.ytd.len() + 1;
    let r = rank(&s.ytd, s.this_ytd);
    put("rank", format!("#{r}"));
    put("ranktext", format!("#{r} of {n} years by {asof_text}"));
    let record = s
        .ytd
        .iter()
        .copied()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .unwrap_or_default();
    put("record", show(topic, record.1));
    put("recordyear", year_label(topic, record.0));
    // The record box: "12 (2011)"; with no data it says "not available" once, not twice.
    put("recordbox", format!("{} ({})", show(topic, record.1), year_label(topic, record.0)));
    put("recordline", format!("Record by {asof_text}: {} in {}", show(topic, record.1), year_label(topic, record.0)));
    let total_record = s
        .totals
        .iter()
        .copied()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    put(
        "recordtotal",
        total_record
            .map(|(y, v)| format!("{} ({})", show(topic, v), year_label(topic, y)))
            .unwrap_or_else(|| missing.clone()),
    );
    let avg_total = mean_normal(&s.totals);
    let rest = avg_total.map(|t| (t - avg).max(0.)).unwrap_or(0.);
    let pace = s.this_ytd + rest;
    put("rest", show(topic, rest));
    put("pace", if avg_total.is_some() { show(topic, pace) } else { missing.clone() });
    put(
        "pacerank",
        if avg_total.is_some() {
            format!("That would rank #{} of {} years", rank(&s.totals, pace), s.totals.len() + 1)
        } else {
            missing.clone()
        },
    );
    let (status, line) = if s.this_ytd > 0. && s.this_ytd >= record.1 {
        ("RECORD PACE", format!("The most on record by {asof_text}"))
    } else if r <= 5 {
        ("NEAR RECORD", format!("Top 5 of {n} years by {asof_text}"))
    } else if s.this_ytd > avg * 1.1 {
        ("ABOVE AVERAGE", format!("{} more than an average year by {asof_text}", show(topic, diff)))
    } else if s.this_ytd < avg * 0.9 {
        ("BELOW AVERAGE", format!("{} less than an average year by {asof_text}", show(topic, -diff)))
    } else {
        ("NEAR AVERAGE", format!("Within 10% of an average year by {asof_text}"))
    };
    put("status", status.into());
    put("statusline", line);

    // Top 10 by this date, this year included (added as an 11th bar when outside the top 10).
    let mut all = s.ytd.clone();
    all.push((s.this_year, s.this_ytd));
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let mut top: Vec<(i32, f64)> = all.iter().take(10).copied().collect();
    for i in 0..10 {
        put(&format!("top{i}.year"), top.get(i).map(|x| year_label(topic, x.0)).unwrap_or_default());
        put(&format!("top{i}.value"), top.get(i).map(|x| show(topic, x.1)).unwrap_or_default());
    }
    if !top.iter().any(|x| x.0 == s.this_year) {
        top.push((s.this_year, s.this_ytd));
    }
    let bars = top
        .iter()
        .map(|(y, v)| format!("{}:{}", year_label(topic, *y), num(topic, *v)))
        .collect::<Vec<_>>()
        .join(",");

    // Similar years: closest by this date, with how they finished.
    let mut near = s.ytd.clone();
    near.sort_by(|a, b| (a.1 - s.this_ytd).abs().total_cmp(&(b.1 - s.this_ytd).abs()).then_with(|| b.0.cmp(&a.0)));
    for i in 0..3 {
        let a = near.get(i);
        put(&format!("analog{i}.year"), a.map(|x| year_label(topic, x.0)).unwrap_or_default());
        put(&format!("analog{i}.ytd"), a.map(|x| format!("By {asof_text}: {}", show(topic, x.1))).unwrap_or_default());
        put(
            &format!("analog{i}.total"),
            a.and_then(|x| s.totals.iter().find(|t| t.0 == x.0))
                .map(|t| format!("Finished: {}", show(topic, t.1)))
                .unwrap_or_default(),
        );
        put(
            &format!("analog{i}.diff"),
            a.map(|x| {
                let d = x.1 - s.this_ytd;
                if show(topic, d.abs()) == show(topic, 0.) { "Same as this year".to_string() } else { format!("{}{} vs this year", if d >= 0. { "+" } else { "-" }, show(topic, d.abs())) }
            })
            .unwrap_or_default(),
        );
    }

    let order = month_order(topic);
    let cumulative = |values: &[f64]| {
        let mut run = 0.;
        values
            .iter()
            .zip(&order)
            .map(|(v, m)| {
                run += v;
                format!("{m}:{}", num(topic, run))
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let plain = |values: &[f64]| {
        values.iter().zip(&order).map(|(v, m)| format!("{m}:{}", num(topic, *v))).collect::<Vec<_>>().join(",")
    };
    let this_label = year_label(topic, s.this_year);
    put("ytd.series", cumulative(&s.normals));
    put("ytd.series2", cumulative(&s.months));
    put("month.series", plain(&s.normals));
    put("month.series2", plain(&s.months));
    put("top.series", bars);
    put("highlight", this_label.clone());
    put("legend", format!("{this_label} so far"));
    put("legend2", "1991–2020 average".into());
    put("note", s.note.clone());
    out
}

// ---------------------------------------------------------------- data

#[derive(Default)]
struct Store {
    /// Preliminary tornado reports this year (UTC time, lon, lat, state abbr).
    reports: Option<(i32, i64, Vec<Lsr>)>,
    reports_checked: i64,
    acis: Option<(GeoView, i64, Acis)>,
}
fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Store::default()))
}

#[derive(Clone, Debug, PartialEq)]
struct Lsr {
    time: i64,
    lon: f64,
    lat: f64,
    state: String,
}

/// Tiny CSV reader for IEM's quoted remarks.
fn csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn parse_lsr_csv(raw: &str) -> Option<Vec<Lsr>> {
    let mut lines = raw.lines();
    let header = csv_fields(lines.next()?.trim_start_matches('\u{feff}'));
    let col = |n: &str| header.iter().position(|h| h == n);
    let (v, la, lo, ty, st) = (col("VALID")?, col("LAT")?, col("LON")?, col("TYPECODE")?, col("STATE")?);
    let mut out = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let f = csv_fields(line);
        if f.len() < header.len() || f[ty] != "T" {
            continue;
        }
        let Ok(t) = chrono::NaiveDateTime::parse_from_str(&f[v], "%Y%m%d%H%M") else { continue };
        let (Ok(lat), Ok(lon)) = (f[la].parse::<f64>(), f[lo].parse::<f64>()) else { continue };
        out.push(Lsr { time: t.and_utc().timestamp(), lon, lat, state: f[st].trim().to_string() });
    }
    Some(out)
}

fn miles(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.1.to_radians(), b.1.to_radians());
    let h = ((la2 - la1) / 2.).sin().powi(2) + la1.cos() * la2.cos() * ((b.0 - a.0).to_radians() / 2.).sin().powi(2);
    3958.8 * 2. * h.sqrt().asin()
}

/// Reports that start a new tornado: a report within 20 minutes and 12 miles of an earlier
/// one (chained along the track) is the same tornado. Same idea as SPC's filtered reports.
fn filtered(reports: &[Lsr]) -> Vec<&Lsr> {
    let mut sorted: Vec<&Lsr> = reports.iter().collect();
    sorted.sort_by_key(|r| r.time);
    let mut out = Vec::new();
    for (i, r) in sorted.iter().enumerate() {
        let dup = sorted[..i]
            .iter()
            .rev()
            .take_while(|p| r.time - p.time <= 20 * 60)
            .any(|p| miles((p.lon, p.lat), (r.lon, r.lat)) <= 12.);
        if !dup {
            out.push(*r);
        }
    }
    out
}

/// ACIS results for the home station(s).
#[derive(Clone, Debug, Default)]
struct Acis {
    asof: Option<NaiveDate>,
    station: String,
    snow_station: String,
    /// Per topic (Rain, Snow, Heat): rows of (year, value through the same date).
    ytd: [Vec<(i32, f64)>; 4],
    /// Per topic: monthly rows ((year, month), value).
    monthly: [BTreeMap<(i32, u32), f64>; 4],
}

fn acis_value(v: &serde_json::Value) -> Option<f64> {
    let s = v.as_str()?.trim();
    match s {
        "T" => Some(0.),
        "M" | "S" | "" => None,
        s => s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok(),
    }
}

/// Rows of [date, v1, v2, ...] → per column, (year, value) or ((year, month), value).
fn acis_columns(v: &serde_json::Value, cols: usize) -> Vec<Vec<(String, f64)>> {
    let mut out = vec![Vec::new(); cols];
    for row in v.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
        let Some(row) = row.as_array() else { continue };
        let Some(date) = row.first().and_then(|d| d.as_str()) else { continue };
        for (i, col) in out.iter_mut().enumerate() {
            if let Some(x) = row.get(i + 1).and_then(acis_value) {
                col.push((date.to_string(), x));
            }
        }
    }
    out
}

async fn fetch_acis(home: GeoView) -> Option<Acis> {
    let (station, snow) = crate::acis::stations(home.lat, home.lon).await.ok()?;
    // Two days back: the station's latest day is often still incomplete.
    let asof = chrono::Local::now().date_naive().pred_opt()?.pred_opt()?;
    let md = asof.format("%m-%d").to_string();
    let ytd = |sid: &str, elems: serde_json::Value| {
        serde_json::json!({ "sid": sid, "sdate": format!("1850-{md}"), "edate": asof.to_string(), "elems": elems })
    };
    let monthly = |sid: &str, elems: serde_json::Value| {
        serde_json::json!({ "sid": sid, "sdate": "por", "edate": asof.to_string(), "elems": elems })
    };
    let mut out = Acis { asof: Some(asof), station: station.name.clone(), ..Acis::default() };
    let main_ytd = crate::acis::query(ytd(
        &station.sid,
        serde_json::json!([
            { "name": "pcpn", "interval": [1, 0, 0], "duration": "ytd", "reduce": "sum", "maxmissing": 10 },
            { "name": "maxt", "interval": [1, 0, 0], "duration": "ytd", "reduce": "cnt_ge_90", "maxmissing": 10 },
            { "name": "gdd", "base": 50, "interval": [1, 0, 0], "duration": "ytd", "reduce": "sum", "maxmissing": 10 },
        ]),
    ))
    .await
    .ok()?;
    let main_month = crate::acis::query(monthly(
        &station.sid,
        serde_json::json!([
            { "name": "pcpn", "interval": "mly", "duration": "mly", "reduce": "sum", "maxmissing": 3 },
            { "name": "maxt", "interval": "mly", "duration": "mly", "reduce": "cnt_ge_90", "maxmissing": 3 },
            { "name": "gdd", "base": 50, "interval": "mly", "duration": "mly", "reduce": "sum", "maxmissing": 3 },
        ]),
    ))
    .await
    .ok()?;
    let year = |d: &str| d.get(..4).and_then(|y| y.parse::<i32>().ok());
    let ym = |d: &str| Some((year(d)?, d.get(5..7)?.parse::<u32>().ok()?));
    let ytd_cols = acis_columns(&main_ytd, 3);
    let month_cols = acis_columns(&main_month, 3);
    for (slot, col) in [(0usize, 0usize), (2, 1), (3, 2)] {
        out.ytd[slot] = ytd_cols[col].iter().filter_map(|(d, v)| Some((year(d)?, *v))).collect();
        out.monthly[slot] = month_cols[col].iter().filter_map(|(d, v)| Some((ym(d)?, *v))).collect();
    }
    let snow_station = snow.unwrap_or(station);
    out.snow_station = snow_station.name.clone();
    if let (Ok(sy), Ok(sm)) = (
        crate::acis::query(ytd(
            &snow_station.sid,
            serde_json::json!([{ "name": "snow", "interval": [1, 0, 0], "duration": "std", "season_start": "07-01", "reduce": "sum", "maxmissing": 10 }]),
        ))
        .await,
        crate::acis::query(monthly(
            &snow_station.sid,
            serde_json::json!([{ "name": "snow", "interval": "mly", "duration": "mly", "reduce": "sum", "maxmissing": 3 }]),
        ))
        .await,
    ) {
        // Key snow by season start year: the row for date Y-MM-DD is season Y (Jul..Dec) or Y-1.
        let shift = if asof.month() < 7 { 1 } else { 0 };
        out.ytd[1] = acis_columns(&sy, 1)[0].iter().filter_map(|(d, v)| Some((year(d)? - shift, *v))).collect();
        out.monthly[1] = acis_columns(&sm, 1)[0].iter().filter_map(|(d, v)| Some((ym(d)?, *v))).collect();
    }
    Some(out)
}

/// Turn one ACIS topic into a comparable series.
fn acis_series(topic: Topic, a: &Acis) -> Option<Series> {
    let slot = match topic {
        Topic::Rain => 0,
        Topic::Snow => 1,
        Topic::Heat => 2,
        Topic::Gdd => 3,
        Topic::Tornado => return None,
    };
    let asof = a.asof?;
    let this_year = if topic == Topic::Snow && asof.month() < 7 { asof.year() - 1 } else { asof.year() };
    let this_ytd = a.ytd[slot].iter().find(|x| x.0 == this_year)?.1;
    let ytd: Vec<(i32, f64)> = a.ytd[slot].iter().copied().filter(|x| x.0 < this_year).collect();
    let sm = start_month(topic);
    // (year, month) of the i-th month of a year/season that starts in `y`.
    let at = |y: i32, i: u32| {
        let m = (sm - 1 + i) % 12 + 1;
        (if m < sm { y + 1 } else { y }, m)
    };
    let months_of = |y: i32| -> Option<Vec<f64>> { (0..12).map(|i| a.monthly[slot].get(&at(y, i)).copied()).collect() };
    let totals: Vec<(i32, f64)> = ytd.iter().filter_map(|(y, _)| Some((*y, months_of(*y)?.iter().sum()))).collect();
    let mut normals = vec![0.; 12];
    for (i, n) in normals.iter_mut().enumerate() {
        let vals: Vec<f64> = (1991..=2020).filter_map(|y| a.monthly[slot].get(&at(y, i as u32)).copied()).collect();
        if vals.len() < 20 {
            return None;
        }
        *n = vals.iter().sum::<f64>() / vals.len() as f64;
    }
    // This year's months: complete ones from the monthly rows, the current one = rest of YTD.
    let elapsed = ((asof.month() + 12 - sm) % 12) as usize;
    // A month the station left incomplete shows as 0 and the note says so; the year-to-date
    // total (ACIS, up to 10 missing days) stays the number that is compared.
    let known: Vec<Option<f64>> = (0..elapsed).map(|i| a.monthly[slot].get(&at(this_year, i as u32)).copied()).collect();
    let gaps = known.iter().any(|m| m.is_none());
    let mut months: Vec<f64> = known.iter().map(|m| m.unwrap_or(0.)).collect();
    months.push(if gaps { 0. } else { (this_ytd - months.iter().sum::<f64>()).max(0.) });
    let station = if topic == Topic::Snow { &a.snow_station } else { &a.station };
    Some(Series {
        ytd,
        totals,
        this_year,
        this_ytd,
        months,
        normals,
        asof: Some(asof),
        scope: format!("{} • NOAA climate station", title_case(station)),
        source: "Source: NOAA Regional Climate Centers (ACIS) • NWS cooperative and ASOS records".into(),
        note: format!(
            "{}{}",
            match topic {
                Topic::Snow => "Season runs July 1 – June 30 • Past seasons compared through the same date",
                Topic::Heat => "Days with a high of 90°F or more • Past years compared through the same date",
                Topic::Gdd => "Growing degree days, base 50°F, since Jan 1 • Past years compared through the same date",
                _ => "Past years compared through the same date • Years with missing days left out",
            },
            if gaps { " • Some months incomplete at the station" } else { "" }
        ),
    })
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

/// Tornado series from the SPC archive rows plus this year's filtered reports.
fn tornado_series(
    records: &[super::tornado_history::Record],
    reports: &[Lsr],
    this_year: i32,
    asof: NaiveDate,
    state: Option<(u8, &str, &str)>,
) -> Option<Series> {
    let mut ytd: BTreeMap<i32, f64> = BTreeMap::new();
    let mut totals: BTreeMap<i32, f64> = BTreeMap::new();
    let mut by_month: BTreeMap<(i32, u32), f64> = BTreeMap::new();
    let md = (asof.month(), asof.day());
    for r in records {
        let counted = match state {
            Some((fips, _, _)) => r.in_state(fips),
            None => r.whole(),
        };
        if !counted || r.date.year() >= this_year {
            continue;
        }
        let y = r.date.year();
        *totals.entry(y).or_default() += 1.;
        *by_month.entry((y, r.date.month())).or_default() += 1.;
        if (r.date.month(), r.date.day()) <= md {
            *ytd.entry(y).or_default() += 1.;
        }
    }
    let (first, last) = (*totals.keys().next()?, *totals.keys().last()?);
    if last < 2020 || first > 1991 {
        return None;
    }
    // Zero-tornado years still count (common for small states).
    let ytd: Vec<(i32, f64)> = (first..=last).map(|y| (y, ytd.get(&y).copied().unwrap_or(0.))).collect();
    let totals: Vec<(i32, f64)> = (first..=last).map(|y| (y, totals.get(&y).copied().unwrap_or(0.))).collect();
    let normals = (1..=12u32)
        .map(|m| (1991..=2020).map(|y| by_month.get(&(y, m)).copied().unwrap_or(0.)).sum::<f64>() / 30.)
        .collect();
    let mine: Vec<Lsr> = reports
        .iter()
        .filter(|r| state.is_none_or(|(_, abbr, _)| r.state == abbr))
        .cloned()
        .collect();
    let kept = filtered(&mine);
    let mut months = vec![0.; asof.month() as usize];
    for r in &kept {
        if let Some(d) = chrono::DateTime::from_timestamp(r.time, 0) {
            if d.year() == this_year && d.month() <= asof.month() {
                months[d.month() as usize - 1] += 1.;
            }
        }
    }
    let gap = if last < this_year - 1 {
        format!(" • SPC archive ends {last}; {} not yet final", last + 1)
    } else {
        String::new()
    };
    Some(Series {
        ytd,
        totals,
        this_year,
        this_ytd: months.iter().sum(),
        months,
        normals,
        asof: Some(asof),
        scope: match state {
            Some((_, _, name)) => name.to_string(),
            None => "United States".into(),
        },
        source: "Source: NWS Storm Prediction Center archive • This year: preliminary NWS storm reports (IEM)".into(),
        note: format!("{this_year} is preliminary: filtered reports, one per track, may change after surveys{gap}"),
    })
}

/// Download what the year comparisons need. Tornado reports hourly; ACIS every 6 hours.
pub(super) async fn refresh(home: GeoView) {
    let now = chrono::Utc::now();
    let due_reports = store().lock().is_ok_and(|s| now.timestamp() - s.reports_checked >= 3600);
    if due_reports {
        if let Ok(mut s) = store().lock() {
            s.reports_checked = now.timestamp();
        }
        let year = now.year();
        let url = format!(
            "https://mesonet.agron.iastate.edu/cgi-bin/request/gis/lsr.py?sts={year}-01-01T00:00Z&ets={}&type=TORNADO&fmt=csv",
            now.format("%Y-%m-%dT%H:%MZ")
        );
        if let Some(rows) = super::report_feed::get_bytes(&url, Duration::from_secs(60))
            .await
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|raw| parse_lsr_csv(&raw))
        {
            if let Ok(mut s) = store().lock() {
                s.reports = Some((year, now.timestamp(), rows));
            }
        }
    }
    let due_acis = store().lock().is_ok_and(|s| match &s.acis {
        Some((h, at, _)) => *h != home || now.timestamp() - at >= 6 * 3600,
        None => true,
    });
    if due_acis {
        if let Some(a) = fetch_acis(home).await {
            if let Ok(mut s) = store().lock() {
                s.acis = Some((home, now.timestamp(), a));
            }
        }
    }
}

fn home_state(settings: &Settings) -> Option<(u8, &'static str, &'static str)> {
    let scope = super::observed::report_scope(settings, super::observed::Coverage::State);
    let fips = scope.states.first()?;
    let info = crate::winter::STATES.iter().find(|s| s.0 == fips)?;
    Some((fips.parse().ok()?, info.1, info.2))
}

pub(super) fn bind(b: &mut Bindings, settings: &Settings) {
    let (reports, acis) = match store().lock() {
        Ok(s) => (s.reports.clone(), s.acis.as_ref().map(|x| x.2.clone())),
        Err(_) => (None, None),
    };
    let records = super::tornado_history::records();
    let tornado = |state| -> Option<Series> {
        let (year, at, rows) = reports.as_ref()?;
        let asof = chrono::DateTime::from_timestamp(*at, 0)?.date_naive();
        tornado_series(records.as_deref()?, rows, *year, asof, state)
    };
    let state = home_state(settings);
    let sets = [
        (Topic::Tornado, Scope::State, state.and_then(|s| tornado(Some(s)))),
        (Topic::Tornado, Scope::National, tornado(None)),
        (Topic::Rain, Scope::Station, acis.as_ref().and_then(|a| acis_series(Topic::Rain, a))),
        (Topic::Snow, Scope::Station, acis.as_ref().and_then(|a| acis_series(Topic::Snow, a))),
        (Topic::Heat, Scope::Station, acis.as_ref().and_then(|a| acis_series(Topic::Heat, a))),
        (Topic::Gdd, Scope::Station, acis.as_ref().and_then(|a| acis_series(Topic::Gdd, a))),
    ];
    for (topic, scope, series) in sets {
        let p = prefix(topic, scope);
        for (k, v) in fields(topic, series.as_ref()) {
            b.set(&format!("{p}.{k}"), &v);
        }
        if series.is_none() && topic == Topic::Tornado && scope == Scope::State {
            b.set(&format!("{p}.scope"), state.map(|s| s.2).unwrap_or("State not available yet"));
        }
    }
}

// ---------------------------------------------------------------- layout

struct Body {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    social: bool,
    portrait: bool,
}
fn body(fmt: Fmt) -> Body {
    match fmt {
        Fmt::Wide => Body { x: 80., y: 190., w: 1760., h: 740., social: false, portrait: false },
        Fmt::Square => Body { x: 54., y: 196., w: 972., h: 764., social: true, portrait: false },
        Fmt::Portrait => Body { x: 54., y: 240., w: 972., h: 1490., social: true, portrait: true },
    }
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let (topic, style, scope, fmt) = parse_key(key)?;
    let p = prefix(topic, scope);
    let t = |f: &str| format!("{{{{{p}.{f}}}}}");
    let title = title(topic, style);
    let category = if topic == Topic::Tornado { "Tornado" } else { "Climate" };
    let mut d = match fmt {
        Fmt::Wide => super::reference::frame(&title, category, &t("period"), &t("source")),
        _ => super::reference::social_frame(&title, category, &t("period"), &t("source"), fmt == Fmt::Portrait),
    };
    let b = body(fmt);
    let label = super::reference::label;
    let small = if b.social { 26. } else { 30. };
    label(&mut d, "Scope", (b.x, b.y, b.w, 56.), &t("scope"), if b.social { 34. } else { 38. }, "$text", Align::Left);
    let top = b.y + 70.;
    let bottom = b.y + b.h;
    // Stat panel helper: heading + big value.
    let stat = |d: &mut GraphicDoc, i: usize, (x, y, w, h): (f32, f32, f32, f32), head: &str, value: String, size: f32| {
        d.layers.push(
            crate::gfx::templates::panel(&format!("Stat {i}"), x, y, w, h).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.08, 0.4),
        );
        label(d, &format!("Stat heading {i}"), (x + 18., y + 12., w - 36., 38.), head, small * 0.9, "$muted", Align::Left);
        label(d, &format!("Stat value {i}"), (x + 18., y + 54., w - 36., h - 66.), &value, size, "$text", Align::Left);
    };
    // Three panels in a row (stacked on portrait). Returns the y below them.
    let row3 = |d: &mut GraphicDoc, y: f32, items: [(&str, String); 3]| -> f32 {
        let h = if b.social { 140. } else { 150. };
        for (i, (head, value)) in items.into_iter().enumerate() {
            let rect = if b.portrait {
                (b.x, y + i as f32 * (h + 16.), b.w, h)
            } else {
                let w = (b.w - 36.) / 3.;
                (b.x + i as f32 * (w + 18.), y, w, h)
            };
            stat(d, i, rect, head, value, if b.social && !b.portrait { 40. } else { 50. });
        }
        if b.portrait { y + 3. * (h + 16.) } else { y + h + 20. }
    };
    let chart = |d: &mut GraphicDoc, (x, y, w, h): (f32, f32, f32, f32), kind: ChartKind, series: String, series2: String, color: &str, color2: &str, values: bool, highlight: String| {
        d.layers.push(
            Layer::new(
                "Comparison chart",
                x,
                y,
                w,
                h,
                LayerKind::Chart {
                    chart: kind,
                    series,
                    series2,
                    color: color.into(),
                    color2: color2.into(),
                    text_color: "$text".into(),
                    show_values: values,
                    min: Some(0.),
                    max: None,
                    unit: String::new(),
                    highlight,
                    note: String::new(),
                },
            )
            .with_anim(AnimKind::Fade, 0.3, 0.5),
        );
    };
    let note_h = if b.portrait { 60. } else { 44. };
    let legend_y = bottom - note_h - 52.;
    let legends = |d: &mut GraphicDoc, first: &str, second: &str| {
        label(d, "Legend this year", (b.x, legend_y, b.w * 0.5, 46.), first, small, "$primary", Align::Left);
        label(d, "Legend average", (b.x + b.w * 0.5, legend_y, b.w * 0.5, 46.), second, small, "#FFCC66", Align::Right);
    };
    match style {
        Style::Ytd => {
            let y = row3(&mut d, top, [
                ("THIS YEAR SO FAR", t("this")),
                ("AVERAGE BY THIS DATE", t("avg")),
                ("RECORD BY THIS DATE", t("recordbox")),
            ]);
            chart(&mut d, (b.x, y, b.w, legend_y - y - 8.), ChartKind::Line, t("ytd.series"), t("ytd.series2"), "#FFCC66", "$primary", false, String::new());
            legends(&mut d, &t("legend"), &t("legend2"));
        }
        Style::Top10 => {
            label(&mut d, "Rank line", (b.x, top, b.w, 56.), &t("ranktext"), small * 1.15, "$primary", Align::Left);
            let y = top + 70.;
            chart(&mut d, (b.x, y, b.w, legend_y - y - 8.), ChartKind::Bar, t("top.series"), String::new(), "$primary", "#FFCC66", true, t("highlight"));
            label(&mut d, "Legend", (b.x, legend_y, b.w, 46.), &format!("Ranked by total through {} • gold bar = {}", t("asof"), t("thisyear")), small, "$muted", Align::Left);
        }
        Style::Pace => {
            let (hy, hh) = if b.portrait { (top + 40., 520.) } else if b.social { (top + 10., 330.) } else { (top + 10., 330.) };
            d.layers.push(crate::gfx::templates::panel("Pace panel", b.x, hy, b.w, hh).with_anim(AnimKind::Pop, 0.15, 0.45));
            label(&mut d, "Pace heading", (b.x + 24., hy + 20., b.w - 48., 50.), &format!("{} {} IS ON PACE FOR", t("thisyear"), noun(topic).to_uppercase()), small * 1.1, "$muted", Align::Center);
            label(&mut d, "Pace value", (b.x + 24., hy + 80., b.w - 48., hh - 170.), &t("pace"), if b.portrait { 170. } else { 140. }, "$primary", Align::Center);
            label(&mut d, "Pace rank", (b.x + 24., hy + hh - 80., b.w - 48., 56.), &t("pacerank"), small * 1.2, "$text", Align::Center);
            let y = hy + hh + 24.;
            row3(&mut d, y, [
                ("SO FAR", t("this")),
                ("AVERAGE REST OF YEAR", format!("+{}", t("rest"))),
                ("RECORD YEAR", t("recordtotal")),
            ]);
        }
        Style::Record => {
            let (hy, hh) = if b.portrait { (top + 30., 460.) } else { (top + 10., 300.) };
            d.layers.push(crate::gfx::templates::panel("Status panel", b.x, hy, b.w, hh).with_anim(AnimKind::Pop, 0.15, 0.45));
            label(&mut d, "Status", (b.x + 24., hy + 30., b.w - 48., hh * 0.45), &t("status"), if b.portrait { 110. } else { 96. }, "$primary", Align::Center);
            label(&mut d, "Status line", (b.x + 24., hy + hh * 0.55, b.w - 48., 60.), &t("statusline"), small * 1.25, "$text", Align::Center);
            label(&mut d, "Rank", (b.x + 24., hy + hh * 0.55 + 70., b.w - 48., 50.), &t("ranktext"), small, "$muted", Align::Center);
            row3(&mut d, hy + hh + 24., [
                ("THIS YEAR SO FAR", t("this")),
                ("RECORD BY THIS DATE", t("recordbox")),
                ("DIFFERENCE FROM AVERAGE", t("diff")),
            ]);
        }
        Style::Analog => {
            label(&mut d, "This year line", (b.x, top, b.w, 56.), &format!("{}: {} by {}", t("thisyear"), t("this"), t("asof")), small * 1.15, "$primary", Align::Left);
            let y = top + 74.;
            let avail = legend_y + 52. - y;
            let big: f32 = if b.portrait { 96. } else if b.social { 62. } else { 100. };
            let line_h: f32 = if b.social && !b.portrait { 44. } else { 54. };
            // Year, three lines and padding: panels fit their content and sit centred.
            let content = 18. + big * 1.2 + 12. + 3. * line_h + 24.;
            for i in 0..3 {
                let (x, py, w, h) = if b.portrait {
                    let h = (avail - 40.) / 3.;
                    (b.x, y + i as f32 * (h + 20.), b.w, h)
                } else {
                    let w = (b.w - 40.) / 3.;
                    let h = content.min(avail - 10.);
                    (b.x + i as f32 * (w + 20.), y + ((avail - 10. - h) / 2.).max(0.), w, h)
                };
                d.layers.push(crate::gfx::templates::panel(&format!("Analog {i}"), x, py, w, h).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.1, 0.4));
                let py = py + ((h - content) / 2.).max(0.);
                label(&mut d, &format!("Analog year {i}"), (x + 20., py + 18., w - 40., big * 1.2), &t(&format!("analog{i}.year")), big, "$text", Align::Center);
                let ly = py + 30. + big * 1.2;
                for (j, f) in ["ytd", "diff", "total"].iter().enumerate() {
                    label(
                        &mut d,
                        &format!("Analog {f} {i}"),
                        (x + 20., ly + j as f32 * line_h, w - 40., line_h - 6.),
                        &t(&format!("analog{i}.{f}")),
                        if b.social && !b.portrait { 22. } else { small },
                        if *f == "total" { "$primary" } else { "$muted" },
                        Align::Center,
                    );
                }
            }
        }
        Style::Monthly => {
            let y = row3(&mut d, top, [
                ("THIS YEAR SO FAR", t("this")),
                ("AVERAGE BY THIS DATE", t("avg")),
                ("RANK BY THIS DATE", t("rank")),
            ]);
            chart(&mut d, (b.x, y, b.w, legend_y - y - 8.), ChartKind::Bar, t("month.series"), t("month.series2"), "#FFCC66", "$primary", false, String::new());
            legends(&mut d, &format!("{} by month (line)", t("thisyear")), "1991–2020 monthly average (bars)");
        }
    }
    label(&mut d, "Note", (b.x, bottom - note_h, b.w, note_h), &t("note"), if b.social { 22. } else { 24. }, "$muted", Align::Left);
    d.template = Some(key.to_string());
    Some(d)
}

// ---------------------------------------------------------------- samples

fn sample_series(topic: Topic) -> Series {
    let (base, step): (f64, f64) = match topic {
        Topic::Tornado => (18., 9.),
        Topic::Rain => (36., 9.),
        Topic::Snow => (3., 4.),
        Topic::Heat => (22., 14.),
        Topic::Gdd => (3900., 350.),
    };
    let ytd: Vec<(i32, f64)> = (1950..2026)
        .map(|y| (y, (base + step * (((y * 37) % 23) as f64 / 11. - 1.)).max(0.)))
        .collect();
    let totals = ytd.iter().map(|(y, v)| (*y, v * 1.12)).collect();
    let normals: Vec<f64> = (0..12).map(|i| base / 12. * (0.75 + 0.5 * (i as f64 * 0.5).sin().abs())).collect();
    let months: Vec<f64> = normals.iter().take(11).map(|v| v * 1.08).collect();
    Series {
        this_ytd: months.iter().sum(),
        ytd,
        totals,
        this_year: 2026,
        months,
        normals,
        asof: NaiveDate::from_ymd_opt(2026, 11, 27),
        scope: "SAMPLE • Sample County".into(),
        source: "SAMPLE ONLY • Not for broadcast".into(),
        note: "SAMPLE • Illustrative values".into(),
    }
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    let Some((topic, _, scope, _)) = doc.template.as_deref().and_then(parse_key) else { return };
    let p = prefix(topic, scope);
    for (k, v) in fields(topic, Some(&sample_series(topic))) {
        doc.data_overrides.push((format!("{p}.{k}"), v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_builds_inside_its_canvas_and_is_listed() {
        let keys = keys();
        assert_eq!(keys.len(), 108);
        for key in &keys {
            let doc = build(key).unwrap_or_else(|| panic!("{key} did not build"));
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing from TEMPLATES");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0., "{key}: {} off canvas", l.name);
                assert!(l.x + l.w <= doc.width as f32 + 0.5, "{key}: {} too wide", l.name);
                assert!(l.y + l.h <= doc.height as f32 + 0.5, "{key}: {} too tall", l.name);
            }
        }
        assert!(build("set_yearcmp__rain_ytd_state").is_none());
        assert!(build("set_yearcmp__tornado_ytd_local").is_none());
    }

    #[test]
    fn comparison_fields_rank_pace_and_analogs() {
        let s = Series {
            ytd: (2000..2020).map(|y| (y, (y - 1999) as f64)).collect(),
            totals: (2000..2020).map(|y| (y, (y - 1999) as f64 + 10.)).collect(),
            this_year: 2026,
            this_ytd: 25.,
            months: vec![5., 20.],
            normals: vec![1.; 12],
            asof: NaiveDate::from_ymd_opt(2026, 2, 10),
            ..Series::default()
        };
        let f: BTreeMap<String, String> = fields(Topic::Tornado, Some(&s)).into_iter().collect();
        assert_eq!(f["rank"], "#1");
        assert_eq!(f["status"], "RECORD PACE");
        assert_eq!(f["record"], "20");
        assert_eq!(f["recordyear"], "2019");
        assert_eq!(f["recordbox"], "20 (2019)");
        // Average YTD 10.5, average total 20.5: an average rest of year adds 10.
        assert_eq!(f["pace"], "35");
        assert_eq!(f["analog0.year"], "2019");
        assert!(f["top.series"].starts_with("2026:25,2019:20,"));
        assert_eq!(f["top.series"].split(',').count(), 10);
        assert_eq!(f["highlight"], "2026");
        assert_eq!(f["ytd.series2"], "Jan:5,Feb:25");
        let missing: BTreeMap<String, String> = fields(Topic::Rain, None).into_iter().collect();
        assert_eq!(missing["this"], super::super::reference::MISSING);
        assert_eq!(missing["ytd.series"], "");
        // No data: the record box says "not available" once, not "x (x)".
        assert_eq!(missing["recordbox"], super::super::reference::MISSING);
    }

    #[test]
    fn lsr_csv_and_track_filter() {
        let raw = "VALID,VALID2,LAT,LON,MAG,WFO,TYPECODE,TYPETEXT,CITY,COUNTY,STATE,SOURCE,REMARK,UGC,UGCNAME,QUALIFIER\n\
202604271300,x,38.00,-87.00,None,PAH,T,TORNADO,A,B,IN,NWS,\"Trees down, roof off\",INC1,B,\n\
202604271310,x,38.05,-86.90,None,PAH,T,TORNADO,A,B,IN,NWS,ok,INC1,B,\n\
202604271500,x,38.05,-86.90,None,PAH,T,TORNADO,A,B,IN,NWS,later,INC1,B,\n\
202604271305,x,30.00,-90.00,None,LIX,T,TORNADO,A,B,LA,NWS,far,LAC1,B,\n\
202604271305,x,30.00,-90.00,None,LIX,H,HAIL,A,B,LA,NWS,hail,LAC1,B,\n";
        let rows = parse_lsr_csv(raw).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].state, "IN");
        // The 13:10 report continues the 13:00 track; 15:00 is a new tornado; LA is separate.
        assert_eq!(filtered(&rows).len(), 3);
    }

    #[test]
    fn acis_series_uses_same_date_rows_and_seasons() {
        let asof = NaiveDate::from_ymd_opt(2026, 2, 15).unwrap();
        let mut a = Acis { asof: Some(asof), station: "X".into(), snow_station: "RIVERTON MUNICIPAL AP".into(), ..Acis::default() };
        for y in 1980..=2025 {
            a.ytd[1].push((y, 10.));
            for m in 1..=12 {
                a.monthly[1].insert((y, m), if (5..=9).contains(&m) { 0. } else { 2. });
            }
        }
        a.monthly[1].insert((2026, 1), 4.);
        // Season 2025–26 so far (keyed 2025): 15 in.
        a.ytd[1].retain(|x| x.0 != 2025);
        a.ytd[1].push((2025, 15.));
        let s = acis_series(Topic::Snow, &a).unwrap();
        assert_eq!(s.this_year, 2025);
        assert_eq!(s.this_ytd, 15.);
        assert!(s.ytd.iter().all(|x| x.0 < 2025));
        // Jul..Feb: 8 months, the last (Feb) partial = 15 - (0+0+0+2+2+2+4).
        assert_eq!(s.months.len(), 8);
        assert_eq!(*s.months.last().unwrap(), 5.);
        assert_eq!(s.totals.first().unwrap().1, 14.);
        assert_eq!(year_label(Topic::Snow, 2025), "2025–26");
        assert_eq!(s.scope, "Riverton Municipal AP • NOAA climate station");
    }

    #[test]
    fn samples_fill_every_field() {
        for key in keys() {
            let mut doc = build(&key).unwrap();
            sample(&mut doc);
            assert!(doc.data_overrides.iter().any(|(k, v)| k.ends_with(".this") && !v.is_empty()), "{key}");
        }
    }
}
