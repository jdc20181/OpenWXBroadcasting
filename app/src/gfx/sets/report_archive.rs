//! Month-to-date and year-to-date NWS Local Storm Reports for the catalog, from the IEM LSR
//! archive over the same area as the rolling 7-day snapshot (`report_feed::covered`).
//! IEM answers at most 10,000 reports per request, so the year is read one calendar month at a
//! time and a month that reaches the cap counts as incomplete (that period then stays "Data not
//! available yet" rather than showing a short count). Memory only: nothing is written to disk.
//! Past months are re-read once a day (late reports get added); the current month every 20 min.
use crate::{config::GeoView, data::StormReport};
use chrono::{Datelike, TimeZone};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// IEM's per-request limit.
const CAP: usize = 10_000;
const CURRENT_EVERY: i64 = 20 * 60;
const PAST_EVERY: i64 = 24 * 3600;

struct Month {
    reports: Vec<StormReport>,
    checked: i64,
}

#[derive(Default)]
struct Store {
    home: [u64; 2],
    /// (year, month) -> that month's reports.
    months: BTreeMap<(i32, u32), Month>,
}

fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Store::default()))
}

fn home_key(home: GeoView) -> [u64; 2] {
    [home.lon.to_bits(), home.lat.to_bits()]
}

/// Local midnight on the first of a month, as a Unix time.
pub(super) fn month_start(year: i32, month: u32) -> Option<i64> {
    chrono::Local.with_ymd_and_hms(year, month, 1, 0, 0, 0).earliest().map(|d| d.timestamp())
}

fn next_month(year: i32, month: u32) -> (i32, u32) {
    if month == 12 { (year + 1, 1) } else { (year, month + 1) }
}

/// The months from `since`'s month through `now`'s month.
fn months_between(since: i64, now: i64) -> Vec<(i32, u32)> {
    let (Some(a), Some(b)) = (chrono::Local.timestamp_opt(since, 0).single(), chrono::Local.timestamp_opt(now, 0).single()) else { return Vec::new() };
    let mut out = Vec::new();
    let (mut y, mut m) = (a.year(), a.month());
    while (y, m) <= (b.year(), b.month()) && out.len() < 24 {
        out.push((y, m));
        (y, m) = next_month(y, m);
    }
    out
}

fn is_current(key: (i32, u32), now: i64) -> bool {
    chrono::Local.timestamp_opt(now, 0).single().is_some_and(|d| (d.year(), d.month()) == key)
}

/// Every report since `since` (Unix time) in the covered area, when each month in between is
/// loaded and fresh; otherwise None.
pub(super) fn reports_since(home: GeoView, since: i64, now: i64) -> Option<Vec<StormReport>> {
    let s = store().lock().ok()?;
    if s.home != home_key(home) {
        return None;
    }
    let mut out = Vec::new();
    for key in months_between(since, now) {
        let m = s.months.get(&key)?;
        let limit = if is_current(key, now) { CURRENT_EVERY * 2 } else { PAST_EVERY * 2 };
        if now - m.checked > limit {
            return None;
        }
        out.extend(m.reports.iter().filter(|r| r.time >= since && r.time <= now).cloned());
    }
    Some(out)
}

/// Decode one month's answer; None for anything malformed or at IEM's cap.
fn decode(value: &serde_json::Value, b: [f64; 4], start: i64, end: i64) -> Option<Vec<StormReport>> {
    if value.get("type")?.as_str()? != "FeatureCollection" {
        return None;
    }
    let features = value.get("features")?.as_array()?;
    if features.len() >= CAP {
        return None;
    }
    let reports = crate::data::parse_lsr(value);
    if reports.len() != features.len() || reports.iter().any(|r| r.time <= 0 || !r.lon.is_finite() || !r.lat.is_finite()) {
        return None;
    }
    Some(reports.into_iter().filter(|r| (start..end).contains(&r.time) && (b[0]..=b[2]).contains(&r.lon) && (b[1]..=b[3]).contains(&r.lat)).collect())
}

fn stamp(t: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%Y-%m-%dT%H:%MZ").to_string())
}

/// Load the months of this year that are missing or due, oldest first.
pub(super) async fn refresh(home: GeoView) {
    let Some(b) = super::report_feed::covered(home) else { return };
    let now = chrono::Utc::now().timestamp();
    let Some(year) = chrono::Local.timestamp_opt(now, 0).single().map(|d| d.year()) else { return };
    let Some(jan1) = month_start(year, 1) else { return };
    if let Ok(mut s) = store().lock() {
        if s.home != home_key(home) {
            *s = Store { home: home_key(home), months: BTreeMap::new() };
        }
        // Last year's months are no longer needed.
        s.months.retain(|k, _| k.0 == year);
    }
    for key in months_between(jan1, now) {
        let due = store().lock().ok().map(|s| match s.months.get(&key) {
            None => true,
            Some(m) => now - m.checked >= if is_current(key, now) { CURRENT_EVERY } else { PAST_EVERY },
        });
        if due != Some(true) {
            continue;
        }
        let Some(start) = month_start(key.0, key.1) else { continue };
        let (ny, nm) = next_month(key.0, key.1);
        let Some(end) = month_start(ny, nm).map(|e| e.min(now)) else { continue };
        let (Some(sts), Some(ets)) = (stamp(start), stamp(end)) else { continue };
        let url = format!("https://mesonet.agron.iastate.edu/geojson/lsr.geojson?sts={sts}&ets={ets}&west={:.2}&south={:.2}&east={:.2}&north={:.2}", b[0], b[1], b[2], b[3]);
        let got = super::report_feed::get_json(&url).await.and_then(|v| decode(&v, b, start, end));
        if let Ok(mut s) = store().lock() {
            if s.home != home_key(home) {
                return;
            }
            match got {
                Some(reports) => {
                    s.months.insert(key, Month { reports, checked: now });
                }
                // A failed or capped month is dropped, so its periods read "not available".
                None => {
                    s.months.remove(&key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_span_the_year_and_capped_answers_fail() {
        let jan1 = month_start(2026, 1).unwrap();
        let nov = month_start(2026, 11).unwrap() + 86_400 * 10;
        let m = months_between(jan1, nov);
        assert_eq!(m.len(), 11);
        assert_eq!(m.first(), Some(&(2026, 1)));
        assert_eq!(m.last(), Some(&(2026, 11)));
        let feature = serde_json::json!({"type":"Feature","geometry":{"type":"Point","coordinates":[-86.9,38.4]},"properties":{"lat":38.4,"lon":-86.9,"valid":"2026-11-05T12:00:00Z","type":"S","typetext":"SNOW","magnitude":"2.0","city":"Test","county":"Test","st":"IN","source":"Public","remark":""}});
        let b = [-90.0, 36.0, -84.0, 41.0];
        let start = month_start(2026, 11).unwrap();
        let end = month_start(2026, 12).unwrap();
        let one = serde_json::json!({"type":"FeatureCollection","features":[feature.clone()]});
        assert_eq!(decode(&one, b, start, end).map(|r| r.len()), Some(1));
        let capped = serde_json::json!({"type":"FeatureCollection","features":vec![feature; CAP]});
        assert!(decode(&capped, b, start, end).is_none());
    }
}
