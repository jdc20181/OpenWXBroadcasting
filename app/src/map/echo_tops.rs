//! Echo-top trend for a storm (CWXB-178): how tall a storm is, scan by scan, from the NWS
//! Enhanced Echo Tops product (Level III product 135, tgftp.nws.noaa.gov DS.135et). The server
//! keeps about 250 numbered scans per radar, so the last hour is available at once, without the
//! app having been open. A storm is followed back along its own motion, and the tallest echo
//! (18 dBZ or more) near it is taken from each scan.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use crate::data::StormCell;
use crate::map::dualpol::{decode, RadialScan};
use crate::map::geo::{haversine_km, KM_PER_MILE};

/// Scans kept and charted (a storm-mode radar sends one every 4-7 minutes: about an hour).
const SCANS: usize = 10;
/// Older scans than this are left out of a trend.
const MAX_AGE_S: i64 = 80 * 60;
const REFRESH: Duration = Duration::from_secs(150);
const RETRY: Duration = Duration::from_secs(90);
/// How far from the storm's centre its top may be.
const NEAR_KM: f64 = 10.0;
/// Closer to the radar than this the beam can't reach the top of a tall storm.
const CONE_KM: f64 = 35.0;

/// One scan of a storm: time (Unix seconds), top in thousands of feet, and whether the radar's
/// highest beam was still inside the storm (the real top is higher).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Top {
    pub time: i64,
    pub kft: f32,
    pub topped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    /// Radar the tops come from ("VWX").
    pub site: &'static str,
    /// Oldest first.
    pub tops: Vec<Top>,
}

impl Trend {
    pub fn latest(&self) -> Option<Top> {
        self.tops.last().copied()
    }

    /// Change in thousands of feet and minutes, from the scan closest to 30 minutes before the
    /// newest one. None with less than 10 minutes of scans.
    pub fn change(&self) -> Option<(f32, i64)> {
        let last = self.latest()?;
        let from = self.tops.iter().min_by_key(|t| (last.time - t.time - 30 * 60).abs())?;
        let minutes = (last.time - from.time) / 60;
        (minutes >= 10).then_some((last.kft - from.kft, minutes))
    }

    /// "42,000 ft" ("at least 52,000 ft" when the radar couldn't see the top).
    pub fn height_text(&self) -> String {
        match self.latest() {
            Some(t) => format!("{}{:.0},000 ft", if t.topped { "at least " } else { "" }, t.kft),
            None => String::new(),
        }
    }

    /// "Growing (up 6,000 ft in 29 min)", "Shrinking (…)" or "Steady". Echo tops come in steps
    /// of 1,000 ft and jump with the radar's beam spacing, so under 3,000 ft is steady.
    pub fn change_text(&self) -> String {
        match self.change() {
            Some((d, min)) if d >= 3.0 => format!("Growing (up {d:.0},000 ft in {min} min)"),
            Some((d, min)) if d <= -3.0 => format!("Shrinking (down {:.0},000 ft in {min} min)", -d),
            Some(_) => "Steady".into(),
            None => String::new(),
        }
    }

    pub fn summary(&self) -> String {
        match (self.height_text(), self.change_text()) {
            (h, c) if c.is_empty() => h,
            (h, c) => format!("{h}, {}", c.to_lowercase()),
        }
    }

    /// Chart points: local clock time and height in thousands of feet.
    pub fn series(&self) -> Vec<(String, f32)> {
        self.tops
            .iter()
            .map(|t| {
                let label = chrono::DateTime::from_timestamp(t.time, 0).map(|d| d.with_timezone(&chrono::Local).format("%-I:%M").to_string());
                (label.unwrap_or_default(), t.kft)
            })
            .collect()
    }
}

/// Enhanced Echo Tops level -> (thousands of feet, topped). The product's data mask is 0x7F
/// (scale 1, offset 2) and 0x80 flags a top above the highest beam. 0 is nothing over the
/// threshold and 1 is bad data.
fn level_top(level: u8) -> Option<(f32, bool)> {
    let data = level & 0x7F;
    (data >= 2).then(|| ((data - 2) as f32, level & 0x80 != 0))
}

/// The tallest echo within `near_km` of a point.
fn max_top(scan: &RadialScan, lat: f64, lon: f64, near_km: f64) -> Option<(f32, bool)> {
    let range = haversine_km(scan.site_lat, scan.site_lon, lat, lon);
    let first = ((range - near_km - scan.first_km) / scan.gate_km).floor().max(0.0) as usize;
    let last = ((range + near_km - scan.first_km) / scan.gate_km).ceil().max(0.0) as usize;
    let coslat = scan.site_lat.to_radians().cos().max(0.05);
    let mut best: Option<(f32, bool)> = None;
    for (start, width, levels) in &scan.radials {
        let (sin, cos) = ((start + width / 2.0) as f64).to_radians().sin_cos();
        let end = last.min(levels.len().saturating_sub(1));
        for gate in first..=end {
            let Some(top) = levels.get(gate).copied().and_then(level_top) else { continue };
            if best.is_some_and(|b| top.0 <= b.0) {
                continue;
            }
            let km = scan.first_km + (gate as f64 + 0.5) * scan.gate_km;
            let (glat, glon) = (scan.site_lat + km * cos / 111.2, scan.site_lon + km * sin / (111.2 * coslat));
            if haversine_km(lat, lon, glat, glon) <= near_km {
                best = Some(top);
            }
        }
    }
    best
}

/// Where a storm was `seconds` ago, from its present motion.
fn position_before(cell: &StormCell, seconds: i64) -> (f64, f64) {
    let Some(m) = cell.motion.as_ref().filter(|m| m.speed_mph >= 3.0) else { return (cell.lat, cell.lon) };
    let km = m.speed_mph * KM_PER_MILE * seconds.max(0) as f64 / 3600.0;
    let (sin, cos) = m.heading_deg.to_radians().sin_cos();
    (cell.lat - km * cos / 111.2, cell.lon - km * sin / (111.2 * cell.lat.to_radians().cos().max(0.05)))
}

/// A storm's tops from a set of scans. `seen` is when the cell's position was current.
fn tops_for(scans: &BTreeMap<i64, Arc<RadialScan>>, cell: &StormCell, seen: i64) -> Vec<Top> {
    scans
        .values()
        .filter(|s| (seen - s.time) <= MAX_AGE_S)
        .filter_map(|s| {
            let (lat, lon) = position_before(cell, seen - s.time);
            let (kft, topped) = max_top(s, lat, lon, NEAR_KM)?;
            Some(Top { time: s.time, kft, topped })
        })
        .collect()
}

/// The radar to read a storm's top from: the nearest one that isn't almost under the storm, or
/// the nearest when no other is within 230 km.
fn site_for(lat: f64, lon: f64) -> &'static str {
    let mut near: Vec<(f64, &'static str)> =
        crate::data::NEXRAD_SITES.iter().map(|s| (haversine_km(lat, lon, s.2, s.3), s.0)).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.iter().find(|(km, _)| (CONE_KM..=230.0).contains(km)).or(near.first()).map(|s| s.1).unwrap_or("VWX")
}

/// The server's folder for a radar: K for the lower 48, P for Alaska, Hawaii and Guam, T for
/// Puerto Rico.
fn site_folder(site: &str) -> String {
    let prefix = match crate::data::NEXRAD_SITES.iter().find(|s| s.0 == site) {
        Some(s) if s.3 < -130.0 || s.3 > 100.0 => 'p',
        Some(s) if s.2 < 20.0 => 't',
        _ => 'k',
    };
    format!("https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/DS.135et/SI.{prefix}{}/", site.to_lowercase())
}

/// The newest numbered scans in the server's folder listing, newest first. The numbers wrap
/// around at 250, so they are ordered by the listing's own times.
fn newest_files(listing: &str, count: usize) -> Vec<String> {
    let mut files: Vec<(chrono::NaiveDateTime, String)> = listing
        .split("href=\"sn.")
        .skip(1)
        .filter_map(|part| {
            let number = part.split('"').next().filter(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))?;
            // The date follows in the same table row: "13-Dec-2026 07:52".
            let row = part.split("href=").next()?;
            let time = row.split(['>', '<']).find_map(|t| chrono::NaiveDateTime::parse_from_str(t.trim().get(..17)?, "%d-%b-%Y %H:%M").ok())?;
            Some((time, format!("sn.{number}")))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.into_iter().take(count).map(|f| f.1).collect()
}

#[derive(Default)]
struct SiteTops {
    scans: BTreeMap<i64, Arc<RadialScan>>,
    fetched: Option<Instant>,
    in_flight: bool,
}

fn cache() -> &'static Mutex<HashMap<&'static str, SiteTops>> {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, SiteTops>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

async fn fetch_scans(site: &'static str, full: bool) -> Result<Vec<RadialScan>> {
    let folder = site_folder(site);
    // Already have the history: only the newest few are needed.
    let count = if full { SCANS } else { 3 };
    let listing = String::from_utf8_lossy(&crate::net::get_bytes(&folder).await?).into_owned();
    let files = newest_files(&listing, count);
    if files.is_empty() {
        bail!("no echo-top scans listed for {site}");
    }
    let mut scans = Vec::new();
    for file in files {
        match crate::net::get_bytes(&format!("{folder}{file}")).await.and_then(|b| decode(&b)) {
            Ok(scan) => scans.push(scan),
            Err(e) => log::warn!("echo tops {site} {file}: {e:#}"),
        }
    }
    if scans.is_empty() {
        bail!("no echo-top scan could be read for {site}");
    }
    Ok(scans)
}

/// Marks a site as being fetched when it is due. Returns whether a full history is needed.
fn begin(site: &'static str) -> Option<bool> {
    let mut map = cache().lock().ok()?;
    let slot = map.entry(site).or_default();
    let wait = if slot.scans.is_empty() { RETRY } else { REFRESH };
    if slot.in_flight || slot.fetched.is_some_and(|t| t.elapsed() < wait) {
        return None;
    }
    slot.in_flight = true;
    let newest = slot.scans.keys().next_back().copied().unwrap_or(0);
    Some(chrono::Utc::now().timestamp() - newest > 15 * 60)
}

async fn refresh(site: &'static str, full: bool) {
    let result = fetch_scans(site, full).await;
    if let Err(e) = &result {
        log::warn!("echo tops {site}: {e:#}");
    }
    if let Ok(mut map) = cache().lock() {
        let slot = map.entry(site).or_default();
        slot.in_flight = false;
        slot.fetched = Some(Instant::now());
        slot.scans.extend(result.unwrap_or_default().into_iter().map(|s| (s.time, Arc::new(s))));
        while slot.scans.len() > SCANS {
            slot.scans.pop_first();
        }
    }
}

/// Loads the scans for a storm if they are missing or old, and waits for them.
pub async fn load(lat: f64, lon: f64) {
    let site = site_for(lat, lon);
    if let Some(full) = begin(site) {
        refresh(site, full).await;
    }
}

/// A storm's echo-top trend from the scans already loaded. Never blocks: it starts a background
/// load when the scans are missing or old, and the next call picks them up.
pub fn trend(cell: &StormCell) -> Option<Trend> {
    let site = site_for(cell.lat, cell.lon);
    if let Some(full) = begin(site) {
        crate::net::runtime().spawn(refresh(site, full));
    }
    let scans = cache().lock().ok()?.get(site)?.scans.clone();
    let tops = tops_for(&scans, cell, chrono::Utc::now().timestamp());
    (!tops.is_empty()).then_some(Trend { site, tops })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::CellMotion;

    /// A scan with one 1 km gate set on every radial between two azimuths.
    fn scan(time: i64, azimuths: std::ops::Range<u16>, gate: usize, level: u8) -> Arc<RadialScan> {
        let radials = (0..360u16)
            .map(|az| {
                let mut levels = vec![0u8; 346];
                if azimuths.contains(&az) {
                    levels[gate] = level;
                }
                (az as f32, 1.0, levels)
            })
            .collect();
        Arc::new(RadialScan { site_lat: 38.26, site_lon: -87.72, time, first_km: 0.0, gate_km: 1.0, radials, scale: 1.0, offset: 2.0 })
    }

    #[test]
    fn levels_hold_height_and_topped_flag() {
        assert_eq!(level_top(0), None);
        assert_eq!(level_top(1), None);
        assert_eq!(level_top(0x80), None);
        assert_eq!(level_top(42), Some((40.0, false)));
        assert_eq!(level_top(0x80 | 54), Some((52.0, true)));
    }

    #[test]
    fn newest_files_follow_the_clock_not_the_number() {
        let row = |n: &str, t: &str| format!("<tr><td><a href=\"sn.{n}\">sn.{n}</a></td><td align=\"right\">{t}  </td><td>6.6K</td></tr>\n");
        let html = [
            row("0000", "13-Dec-2026 07:40"),
            row("0001", "13-Dec-2026 07:46"),
            row("0249", "13-Dec-2026 07:30"),
            row("0250", "13-Dec-2026 07:35"),
            row("last", "13-Dec-2026 07:46"),
        ]
        .concat();
        assert_eq!(newest_files(&html, 3), ["sn.0001", "sn.0000", "sn.0250"]);
    }

    #[test]
    fn trend_follows_a_moving_storm() {
        // A storm 100 km due east of the radar now, moving east at 60 mph: 30 minutes ago it was
        // about 48 km closer. A taller storm that stays 100 km out to the west is not picked up.
        let now = 1_800_000_000;
        let lon = -87.72 + 100.0 / (111.2 * 38.26f64.to_radians().cos());
        let cell = StormCell {
            lat: 38.26,
            lon,
            motion: Some(CellMotion { speed_mph: 60.0, heading_deg: 90.0, ..Default::default() }),
            ..Default::default()
        };
        let scans: BTreeMap<i64, Arc<RadialScan>> = [
            (now - 1800, scan(now - 1800, 88..92, 51, 32)),
            (now - 900, scan(now - 900, 268..272, 100, 60)),
            (now, scan(now, 88..92, 100, 0x80 | 42)),
        ]
        .into();
        let trend = Trend { site: "VWX", tops: tops_for(&scans, &cell, now) };
        assert_eq!(trend.tops.iter().map(|t| t.kft).collect::<Vec<_>>(), [30.0, 40.0]);
        assert_eq!(trend.change(), Some((10.0, 30)));
        assert_eq!(trend.summary(), "at least 40,000 ft, growing (up 10,000 ft in 30 min)");
    }

    #[test]
    fn radar_choice_avoids_the_cone_of_silence() {
        // Right over the Evansville radar: another one is used.
        assert_ne!(site_for(38.26, -87.72), "VWX");
        assert_eq!(site_for(38.39, -86.93), "VWX");
        assert!(site_folder("VWX").ends_with("SI.kvwx/"));
    }

    /// Draws the Storm Top Trend graphic with sample scans: `TOPS_OUT=<png> cargo test --
    /// --ignored render_storm_top_trend`.
    #[test]
    #[ignore]
    fn render_storm_top_trend() {
        let out = std::env::var("TOPS_OUT").unwrap_or_else(|_| std::env::temp_dir().join("storm_top_trend.png").display().to_string());
        // A 55 dBZ storm 100 km east of the Evansville radar, growing over nine scans.
        let now = chrono::Utc::now().timestamp();
        let lon = -87.72 + 100.0 / (111.2 * 38.26f64.to_radians().cos());
        let cell = StormCell { lat: 38.26, lon, max_dbz: 55.0, ..Default::default() };
        let heights = [28u8, 30, 31, 34, 36, 35, 38, 41, 42];
        let scans = heights.iter().enumerate().map(|(i, kft)| {
            let time = now - (8 - i as i64) * 360;
            (time, scan(time, 88..92, 100, kft + 2))
        });
        let slot = SiteTops { scans: scans.collect(), fetched: Some(Instant::now()), in_flight: false };
        cache().lock().unwrap().insert(site_for(cell.lat, cell.lon), slot);
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), cells: vec![cell], ..Default::default() };
        let doc = crate::gfx::templates::build("storm_top_trend").expect("template");
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        std::fs::write(&out, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
        eprintln!("{out}");
    }

    /// Live check (network): finds the tallest echo on a radar and prints its trend.
    /// `TOPS_SITE=LOT cargo test -- --ignored echo_tops_live --nocapture`
    #[test]
    #[ignore]
    fn echo_tops_live() {
        let want = std::env::var("TOPS_SITE").unwrap_or_else(|_| "LOT".into());
        let site = crate::data::NEXRAD_SITES.iter().find(|s| s.0 == want).expect("site").0;
        let scans = crate::net::runtime().block_on(fetch_scans(site, true)).expect("scans");
        let newest = scans.iter().max_by_key(|s| s.time).unwrap();
        let mut best = (0.0f32, 0.0, 0.0);
        for (start, _, levels) in &newest.radials {
            for (gate, level) in levels.iter().enumerate() {
                if let Some((kft, _)) = level_top(*level).filter(|t| t.0 > best.0) {
                    best = (kft, *start as f64 + 0.5, gate as f64 + 0.5);
                }
            }
        }
        let (sin, cos) = f64::to_radians(best.1).sin_cos();
        let lat = newest.site_lat + best.2 * cos / 111.2;
        let lon = newest.site_lon + best.2 * sin / (111.2 * newest.site_lat.to_radians().cos());
        eprintln!("{site}: {} scans, {} radials x {} gates, tallest {} kft at {:.0} km", scans.len(), newest.radials.len(), newest.radials[0].2.len(), best.0, best.2);
        assert_eq!(newest.radials.len(), 360);
        let age = chrono::Utc::now().timestamp() - newest.time;
        assert!((-120..3 * 3600).contains(&age), "newest scan is {age} s old");
        assert!(scans.len() >= 5 && best.0 < 80.0);
        let cell = StormCell { lat, lon, ..Default::default() };
        let seen = newest.time;
        let map: BTreeMap<i64, Arc<RadialScan>> = scans.into_iter().map(|s| (s.time, Arc::new(s))).collect();
        let trend = Trend { site, tops: tops_for(&map, &cell, seen) };
        eprintln!("{} | {:?}", trend.summary(), trend.series());
        assert!(best.0 == 0.0 || trend.latest().is_some_and(|t| t.kft == best.0));
    }
}
