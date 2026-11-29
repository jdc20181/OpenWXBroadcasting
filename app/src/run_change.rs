//! "The new model run changed the home forecast": when a fresh run of the same model arrives,
//! compare home's next-48-hour snow and rain totals and next-24-hour high and low with the
//! previous run, and say so when one moves by more than a set amount.
use crate::grid::{Var, WxGrid};

/// Change that counts as worth telling the forecaster about.
pub const SNOW_IN: f32 = 1.0;
pub const RAIN_IN: f32 = 0.5;
pub const TEMP_F: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HomeSummary {
    pub snow: f32,
    pub rain: f32,
    pub high: f32,
    pub low: f32,
}

struct Last {
    model: crate::grid::GridModel,
    run: i64,
    summary: HomeSummary,
}

fn last() -> &'static std::sync::Mutex<Option<Last>> {
    static S: std::sync::OnceLock<std::sync::Mutex<Option<Last>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

fn tf_at(g: &WxGrid, t: i64) -> Option<f32> {
    let i = g.times.iter().position(|x| *x >= t)?;
    if i == 0 {
        return Some(0.);
    }
    let (a, b) = (g.times[i - 1], g.times[i]);
    Some((i - 1) as f32 + (t - a) as f32 / (b - a).max(1) as f32)
}

/// Home's summary from `now` (None when the grid doesn't cover home or the next 48 hours).
pub fn summary(g: &WxGrid, lat: f64, lon: f64, now: i64) -> Option<HomeSummary> {
    let (t0, t24, t48) = (tf_at(g, now)?, tf_at(g, now + 24 * 3600)?, tf_at(g, now + 48 * 3600)?);
    let acc = |v: Var| Some((g.sample(v, t48, lat, lon)? - g.sample(v, t0, lat, lon)?).max(0.));
    let temps: Vec<f32> = (0..=24).filter_map(|h| g.sample(Var::Temp, (t0 + h as f32 * (t24 - t0) / 24.).min(t24), lat, lon)).collect();
    Some(HomeSummary {
        snow: acc(Var::SnowAcc)?,
        rain: acc(Var::RainAcc)?,
        high: temps.iter().copied().reduce(f32::max)?,
        low: temps.iter().copied().reduce(f32::min)?,
    })
}

/// What moved between two runs, in words (empty when nothing moved enough).
pub fn changes(old: &HomeSummary, new: &HomeSummary) -> Vec<String> {
    let mut out = Vec::new();
    let more = |d: f32| if d > 0. { "up" } else { "down" };
    if (new.snow - old.snow).abs() >= SNOW_IN {
        out.push(format!("snow {} to {:.1} in (was {:.1})", more(new.snow - old.snow), new.snow, old.snow));
    }
    if (new.rain - old.rain).abs() >= RAIN_IN {
        out.push(format!("rain {} to {:.2} in (was {:.2})", more(new.rain - old.rain), new.rain, old.rain));
    }
    if (new.high - old.high).abs() >= TEMP_F {
        out.push(format!("high {} to {:.0}°F (was {:.0}°F)", more(new.high - old.high), new.high, old.high));
    }
    if (new.low - old.low).abs() >= TEMP_F {
        out.push(format!("low {} to {:.0}°F (was {:.0}°F)", more(new.low - old.low), new.low, old.low));
    }
    out
}

/// Check a freshly loaded grid. Returns a message when it's a new run of the same model and the
/// home forecast moved enough. The first grid of a session only sets the baseline.
pub fn check(g: &WxGrid, lat: f64, lon: f64, home_label: &str) -> Option<String> {
    let run = *g.times.first()?;
    let now = chrono::Utc::now().timestamp();
    let summary = summary(g, lat, lon, now)?;
    let mut slot = last().lock().ok()?;
    let message = match slot.as_ref() {
        Some(prev) if prev.model == g.model && run > prev.run => {
            let moved = changes(&prev.summary, &summary);
            (!moved.is_empty()).then(|| format!("New {} run changed {}: {}", g.model.label(), if home_label.trim().is_empty() { "the home forecast" } else { home_label }, moved.join(", ")))
        }
        _ => None,
    };
    let keep = match slot.as_ref() {
        Some(prev) => prev.model != g.model || run >= prev.run,
        None => true,
    };
    if keep {
        *slot = Some(Last { model: g.model, run, summary });
    }
    if let (Some(m), Ok(mut r)) = (&message, recent_log().lock()) {
        r.push((now, m.clone()));
        let len = r.len();
        if len > 20 {
            r.drain(..len - 20);
        }
    }
    message
}

fn recent_log() -> &'static std::sync::Mutex<Vec<(i64, String)>> {
    static S: std::sync::OnceLock<std::sync::Mutex<Vec<(i64, String)>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Run-change messages from the last `hours` hours, newest first (for the morning prep sheet).
pub fn recent(hours: i64) -> Vec<(i64, String)> {
    let since = chrono::Utc::now().timestamp() - hours * 3600;
    let mut v: Vec<_> = recent_log().lock().map(|r| r.iter().filter(|x| x.0 >= since).cloned().collect()).unwrap_or_default();
    v.reverse();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_only_big_moves() {
        let a = HomeSummary { snow: 1.0, rain: 0.2, high: 40., low: 28. };
        assert!(changes(&a, &HomeSummary { snow: 1.5, rain: 0.4, high: 43., low: 26. }).is_empty());
        let c = changes(&a, &HomeSummary { snow: 3.2, rain: 0.2, high: 33., low: 28. });
        assert_eq!(c.len(), 2);
        assert!(c[0].starts_with("snow up to 3.2 in"));
        assert!(c[1].starts_with("high down to 33°F"));
    }
}
