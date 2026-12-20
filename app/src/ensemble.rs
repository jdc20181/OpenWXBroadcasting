//! Ensemble forecasts (NOAA GEFS, 31 members, read directly from NOAA) for home and the largest towns
//! in the coverage area: spaghetti and plume charts, mean / spread / percentile / probability
//! maps at towns, confidence by day, and best / likely / worst-case scenarios.

use std::sync::{Mutex, OnceLock};

use anyhow::{anyhow, Result};

#[derive(Clone, Debug, Default)]
pub struct TownEnsemble {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// [member][hour]
    pub temp: Vec<Vec<f32>>,
    pub precip: Vec<Vec<f32>>,
    pub snow: Vec<Vec<f32>>,
}

#[derive(Clone, Debug, Default)]
pub struct Ensemble {
    pub times: Vec<i64>,
    /// Home first.
    pub towns: Vec<TownEnsemble>,
}

fn store() -> &'static Mutex<Option<Ensemble>> {
    static S: OnceLock<Mutex<Option<Ensemble>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

pub fn latest() -> Option<Ensemble> {
    store().lock().ok().and_then(|s| s.clone())
}

pub fn set_latest(e: Ensemble) {
    if let Ok(mut s) = store().lock() {
        *s = Some(e);
    }
}

/// The ensemble for the towns from NOAA's GEFS (31 runs: control + 30), read directly from NOAA's
/// open-data copy (CWXB-80: replaces the Open-Meteo ensemble API). GEFS files are 6-hourly at
/// 0.5°; each run's 6-hour values are spread over the hours (temperature between the 6-hour
/// points, rain and snow evenly over each 6 hours) so the charts keep their hourly layout. Hours
/// start at 00 UTC today and run 7 days.
pub async fn fetch(points: Vec<(String, f64, f64)>) -> Result<Ensemble> {
    use futures_util::{stream, StreamExt};
    anyhow::ensure!(!points.is_empty(), "ensemble: no places");
    let base = "https://noaa-gefs-pds.s3.amazonaws.com";
    let now = chrono::Utc::now().timestamp();
    // Newest run (about 5 hours to publish) whose 7-day file is out.
    let mut cycle = (now - 5 * 3600) - (now - 5 * 3600).rem_euclid(6 * 3600);
    let file = |run: i64, m: usize, lead: i64| {
        let t = chrono::DateTime::from_timestamp(run, 0).unwrap_or_default();
        let (date, hh) = (t.format("%Y%m%d"), t.format("%H"));
        let member = if m == 0 { "gec00".to_string() } else { format!("gep{m:02}") };
        format!("{base}/gefs.{date}/{hh}/atmos/pgrb2ap5/{member}.t{hh}z.pgrb2a.0p50.f{lead:03}")
    };
    let mut run = None;
    for _ in 0..4 {
        if crate::gfx::chance_map::get_text(&format!("{}.idx", file(cycle, 30, 192))).await.is_ok() {
            run = Some(cycle);
            break;
        }
        cycle -= 6 * 3600;
    }
    let run = run.ok_or_else(|| anyhow!("ensemble: no recent NOAA GEFS run"))?;
    let day0 = now - now.rem_euclid(86_400);
    let hours = 7 * 24;
    let last_lead = ((day0 + hours * 3600 - run) / 3600 + 6).div_euclid(6) * 6;
    let leads: Vec<i64> = (0..=last_lead.max(6)).step_by(6).collect();
    let members = crate::gfx::chance_map::GEFS_MEMBERS;
    let coords: std::sync::Arc<Vec<(f64, f64)>> = std::sync::Arc::new(points.iter().map(|p| (p.1, p.2)).collect());
    let jobs: Vec<(usize, i64)> = (0..members).flat_map(|m| leads.iter().map(move |&l| (m, l))).collect();
    // Per (member, lead): temperature (K) and the 6-hour liquid (mm) and snow share, per point.
    type Got = (usize, i64, Vec<f32>, Vec<f32>, Vec<f32>);
    let results: Vec<Result<Got>> = stream::iter(jobs)
        .map(|(m, lead)| {
            let url = file(run, m, lead);
            let coords = coords.clone();
            async move {
                let mut last = anyhow!("not loaded");
                for wait in [0u64, 2, 5] {
                    if wait > 0 {
                        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                    }
                    match gefs_point_file(&url, lead, &coords).await {
                        Ok((t, p, s)) => return Ok((m, lead, t, p, s)),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            }
        })
        .buffer_unordered(16)
        .collect()
        .await;
    let n = points.len();
    // [member][lead index][point]
    let mut temp = vec![vec![vec![f32::NAN; n]; leads.len()]; members];
    let mut liquid = temp.clone();
    let mut snow = temp.clone();
    let mut ok = vec![0usize; members];
    for r in results.into_iter().flatten() {
        let (m, lead, t, p, s) = r;
        let k = (lead / 6) as usize;
        temp[m][k] = t;
        liquid[m][k] = p;
        snow[m][k] = s;
        ok[m] += 1;
    }
    let keep: Vec<usize> = (0..members).filter(|&m| ok[m] * 10 >= leads.len() * 9).collect();
    anyhow::ensure!(keep.len() >= 20, "ensemble: only {} of 31 GEFS runs loaded", keep.len());
    let times: Vec<i64> = (0..hours).map(|h| day0 + h * 3600).collect();
    let series = |m: usize, p: usize, hour_t: i64| -> (f32, f32, f32) {
        // Position in 6-hour steps since the run.
        let x = (hour_t - run) as f32 / 21_600.0;
        let k = x.floor().max(0.0) as usize;
        let f = (x - k as f32).clamp(0.0, 1.0);
        let at = |v: &Vec<Vec<f32>>, i: usize| v.get(i.min(leads.len() - 1)).and_then(|r| r.get(p)).copied().unwrap_or(f32::NAN);
        let t0 = at(&temp[m], k);
        let t1 = at(&temp[m], k + 1);
        let t = if t1.is_finite() { t0 + (t1 - t0) * f } else { t0 };
        // The bucket ending at the next 6-hour point covers this hour.
        let bucket = k + 1;
        let (liq, share) = if hour_t < run || bucket >= leads.len() { (0.0, 0.0) } else { (at(&liquid[m], bucket), at(&snow[m], bucket)) };
        let inch_h = liq.max(0.0) / 25.4 / 6.0;
        ((t - 273.15) * 1.8 + 32.0, inch_h, inch_h * share.clamp(0.0, 1.0) * 10.0)
    };
    let towns = points
        .into_iter()
        .enumerate()
        .map(|(p, (name, lat, lon))| {
            let mut town = TownEnsemble { name, lat, lon, ..TownEnsemble::default() };
            for &m in &keep {
                let rows: Vec<(f32, f32, f32)> = times.iter().map(|&t| series(m, p, t)).collect();
                town.temp.push(rows.iter().map(|r| r.0).collect());
                town.precip.push(rows.iter().map(|r| if r.1.is_finite() { r.1 } else { 0.0 }).collect());
                town.snow.push(rows.iter().map(|r| if r.2.is_finite() { r.2 } else { 0.0 }).collect());
            }
            town
        })
        .collect();
    Ok(Ensemble { times, towns })
}

/// One GEFS member file at the points: 2 m temperature (K), the 6-hour liquid (mm) and the share
/// of it that fell as snow (0..1). Lead 0 has no precipitation.
async fn gefs_point_file(url: &str, lead: i64, points: &std::sync::Arc<Vec<(f64, f64)>>) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
    let index = crate::gfx::chance_map::get_text(&format!("{url}.idx")).await?;
    let lines: Vec<(u64, &str)> = index.lines().filter_map(|l| Some((l.split(':').nth(1)?.parse().ok()?, l))).collect();
    let range_of = |pick: &dyn Fn(&str) -> bool| -> Option<String> {
        let i = lines.iter().position(|(_, l)| pick(l))?;
        Some(match lines.get(i + 1) {
            Some((next, _)) => format!("bytes={}-{}", lines[i].0, next - 1),
            None => format!("bytes={}-", lines[i].0),
        })
    };
    let tmp = range_of(&|l| l.contains(":TMP:2 m above ground:")).ok_or_else(|| anyhow!("GEFS file has no 2 m temperature"))?;
    let tbytes = crate::gfx::chance_map::get(url, Some(tmp)).await?;
    let pts = points.clone();
    let temp = tokio::task::spawn_blocking(move || crate::grid::sample_first_record(&tbytes, &pts).map(|r| r.0)).await??;
    if lead == 0 {
        let zero = vec![0.0; points.len()];
        return Ok((temp, zero.clone(), zero));
    }
    let ((a, b), names) = crate::gfx::chance_map::gefs_range(&index).ok_or_else(|| anyhow!("GEFS file has no precipitation"))?;
    let range = b.map_or(format!("bytes={a}-"), |b| format!("bytes={a}-{b}"));
    let bytes = crate::gfx::chance_map::get(url, Some(range)).await?;
    let pts = points.clone();
    let (liq, share) = tokio::task::spawn_blocking(move || -> Result<(Vec<f32>, Vec<f32>)> {
        let (records, _) = crate::grid::sample_records(&bytes, &pts, names.len())?;
        let pick = |name: &str| names.iter().position(|n| n == name).and_then(|i| records.get(i)).cloned();
        let liq = pick("APCP").ok_or_else(|| anyhow!("no APCP"))?;
        let share = pick("CSNOW").unwrap_or_else(|| vec![0.0; liq.len()]);
        Ok((liq, share))
    }).await??;
    Ok((temp, liq, share))
}

/// Percentile (0-100) of a set of values.
pub fn percentile(values: &[f32], p: f32) -> f32 {
    let mut v: Vec<f32> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let idx = (p / 100.0 * (v.len() - 1) as f32).round() as usize;
    v[idx.min(v.len() - 1)]
}

impl TownEnsemble {
    /// Each member's total over the first `hours`.
    pub fn totals(series: &[Vec<f32>], hours: usize) -> Vec<f32> {
        series.iter().map(|m| m.iter().take(hours).filter(|x| x.is_finite()).sum()).collect()
    }

    /// Each member's daily high for day `d` (0 = today, 24-hour blocks).
    pub fn day_highs(&self, d: usize) -> Vec<f32> {
        self.temp.iter().map(|m| m.iter().skip(d * 24).take(24).copied().filter(|x| x.is_finite()).fold(f32::MIN, f32::max)).filter(|x| *x > -200.0).collect()
    }
}

/// Map value at a town for an ensemble map mode.
pub fn town_value(t: &TownEnsemble, mode: &str) -> Option<(f32, String)> {
    let highs = t.day_highs(1);
    let snow = TownEnsemble::totals(&t.snow, 72);
    let rain = TownEnsemble::totals(&t.precip, 72);
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let spread = |v: &[f32]| {
        let m = mean(v);
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len().max(1) as f32).sqrt()
    };
    let prob = |v: &[f32], th: f32| v.iter().filter(|x| **x >= th).count() as f32 / v.len().max(1) as f32 * 100.0;
    Some(match mode {
        "mean_high" => (mean(&highs), format!("{:.0}°", mean(&highs))),
        "spread_high" => (spread(&highs), format!("±{:.0}°", spread(&highs))),
        "p10_snow" => (percentile(&snow, 10.0), format!("{:.1}\"", percentile(&snow, 10.0))),
        "p90_snow" => (percentile(&snow, 90.0), format!("{:.1}\"", percentile(&snow, 90.0))),
        "prob_snow1" => (prob(&snow, 1.0), format!("{:.0}%", prob(&snow, 1.0))),
        "prob_rain1" => (prob(&rain, 1.0), format!("{:.0}%", prob(&rain, 1.0))),
        "prob_freeze" => {
            let lows: Vec<f32> = t.temp.iter().map(|m| m.iter().take(48).copied().fold(f32::MAX, f32::min)).collect();
            let p = lows.iter().filter(|x| **x <= 32.0).count() as f32 / lows.len().max(1) as f32 * 100.0;
            (p, format!("{p:.0}%"))
        }
        _ => return None,
    })
}

/// Bindings and chart series from the home ensemble.
pub fn bind(b: &mut crate::gfx::bind::Bindings) {
    let Some(e) = latest() else { return };
    let Some(home) = e.towns.first() else { return };
    let label = |i: usize| e.times.get(i).and_then(|t| chrono::DateTime::from_timestamp(*t, 0)).map(|t| t.with_timezone(&chrono::Local).format("%a %-I%p").to_string()).unwrap_or_default();
    // Every 6 hours for 7 days: spaghetti members, mean and percentiles for plumes.
    let idx: Vec<usize> = (0..e.times.len()).step_by(6).collect();
    for (m, member) in home.temp.iter().enumerate() {
        b.set_series(&format!("ens.temp.m{m:02}"), idx.iter().map(|i| (label(*i), member.get(*i).copied().unwrap_or(f32::NAN))).collect());
    }
    for (name, p) in [("p10", 10.0), ("p25", 25.0), ("p50", 50.0), ("p75", 75.0), ("p90", 90.0)] {
        b.set_series(&format!("ens.temp.{name}"), idx.iter().map(|i| (label(*i), percentile(&home.temp.iter().filter_map(|m| m.get(*i).copied()).collect::<Vec<_>>(), p))).collect());
    }
    b.set_series("ens.temp", idx.iter().map(|i| {
        let v: Vec<f32> = home.temp.iter().filter_map(|m| m.get(*i).copied()).filter(|x| x.is_finite()).collect();
        (label(*i), v.iter().sum::<f32>() / v.len().max(1) as f32)
    }).collect());
    let snow = TownEnsemble::totals(&home.snow, 72);
    let rain = TownEnsemble::totals(&home.precip, 72);
    b.set_series("ens.snow72", snow.iter().enumerate().map(|(i, v)| (format!("{i}"), *v)).collect());
    b.set_series("ens.rain72", rain.iter().enumerate().map(|(i, v)| (format!("{i}"), *v)).collect());
    b.set("ens.snow_range", &format!("{:.1}\" to {:.1}\" (most likely {:.1}\")", percentile(&snow, 10.0), percentile(&snow, 90.0), percentile(&snow, 50.0)));
    b.set("ens.rain_range", &format!("{:.2}\" to {:.2}\" (most likely {:.2}\")", percentile(&rain, 10.0), percentile(&rain, 90.0), percentile(&rain, 50.0)));
    b.set("ens.best", &format!("{:.1}\" snow, {:.2}\" rain", percentile(&snow, 10.0), percentile(&rain, 10.0)));
    b.set("ens.likely", &format!("{:.1}\" snow, {:.2}\" rain", percentile(&snow, 50.0), percentile(&rain, 50.0)));
    b.set("ens.worst", &format!("{:.1}\" snow, {:.2}\" rain", percentile(&snow, 90.0), percentile(&rain, 90.0)));
    let mut conf = Vec::new();
    for d in 0..7 {
        let highs = home.day_highs(d);
        if highs.is_empty() {
            continue;
        }
        let m = highs.iter().sum::<f32>() / highs.len() as f32;
        let sd = (highs.iter().map(|x| (x - m).powi(2)).sum::<f32>() / highs.len() as f32).sqrt();
        let c = (100.0 - sd * 8.0).clamp(10.0, 98.0);
        b.set(&format!("ens.day{d}.confidence"), &format!("{c:.0}%"));
        b.set(&format!("ens.day{d}.range"), &format!("{:.0}° to {:.0}°", percentile(&highs, 10.0), percentile(&highs, 90.0)));
        let day = e.times.get(d * 24).and_then(|t| chrono::DateTime::from_timestamp(*t, 0)).map(|t| t.with_timezone(&chrono::Local).format("%a").to_string()).unwrap_or_default();
        conf.push((day, c));
    }
    b.set_series("ens.confidence", conf);
}

#[cfg(test)]
mod tests {
    /// Live check (network): GEFS ensemble for two towns (cargo test -- --ignored --nocapture ensemble_gefs_live).
    #[test]
    #[ignore]
    fn ensemble_gefs_live() {
        let t = std::time::Instant::now();
        let e = crate::net::runtime().block_on(super::fetch(vec![("Home".into(), 38.39, -86.93), ("Evansville".into(), 37.97, -87.57)])).unwrap();
        let home = &e.towns[0];
        println!("GEFS ensemble: {} members, {} hours, {:.1} s", home.temp.len(), e.times.len(), t.elapsed().as_secs_f32());
        let highs = home.day_highs(1);
        println!("tomorrow highs {:.0}..{:.0} F, 72 h rain p50 {:.2} in, snow p90 {:.1} in", super::percentile(&highs, 0.0), super::percentile(&highs, 100.0), super::percentile(&super::TownEnsemble::totals(&home.precip, 72), 50.0), super::percentile(&super::TownEnsemble::totals(&home.snow, 72), 90.0));
        assert!(home.temp.len() >= 20 && e.times.len() == 168);
        assert!(highs.iter().all(|h| (-40.0..120.0).contains(h)));
    }
}
