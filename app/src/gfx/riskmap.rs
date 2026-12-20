//! County risk maps inside graphics (a "Risk map" layer): the counties around home, each filled
//! with the SPC outlook (overall risk or a hazard's chance) or the WPC flood outlook at its
//! centre, with the largest towns labelled. Drawn from the cached Census county outlines, so it
//! needs no map tiles and renders the same in previews, exports and on air.
//!
//! A layer's spec is `<hazard>[:<day>]`: hazard = categorical, tornado, wind, hail or flood;
//! day 1-3 (default 1), e.g. `wind:2`.

use std::sync::{Arc, OnceLock, RwLock};

use tiny_skia::{Color, FillRule, Mask, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::{
    config::Settings,
    data::{SpcArea, WxSnapshot},
    gfx::text::{draw_line, line_metrics, measure, GlyphCache, TextStyle, Weight},
};

/// What the risk maps draw from: the newest outlooks and home.
#[derive(Clone)]
struct Snapshot {
    key: (i64, usize),
    home: (f64, f64),
    /// Per day 1-3: categorical, tornado, wind, hail, flood.
    layers: Vec<[Vec<SpcArea>; 5]>,
    /// Moving storm cells (lat, lon, heading, km/h) for the timing map, and when they were seen.
    cells: Vec<(f64, f64, f64, f64)>,
    cells_at: i64,
    /// Settings > Hatch significant severe areas (SPC "SIG" areas on tornado / wind / hail maps).
    sig_hatch: bool,
    /// Model arrival maps (CWXB-233): [any precipitation, snow].
    arrival: [Option<Arc<Arrival>>; 2],
}

/// When precipitation (or snow) reaches each county by the model, in three time windows.
#[derive(Debug, Clone, Default)]
pub struct Arrival {
    /// Model the times came from ("HRRR", "NBM", "GFS").
    pub model: &'static str,
    /// Per county of the home region (same order as the map): window 0-2, or None (little to none).
    county: Vec<Option<u8>>,
    /// Window labels ("7A-12P"; "Tue 1A-6A" when a window starts on a later day).
    pub labels: [String; 3],
    /// Day of the first window (local, "2026-12-14"), for the date badge; empty when none.
    pub date: String,
}

/// Arrival windows: early, middle, late.
pub const ARRIVAL_COLORS: [&str; 3] = ["#2F6FDE", "#3FBF6F", "#F2C531"];
/// Counties where the model shows little to none.
pub const ARRIVAL_NONE: &str = "#DADDE2";

// ---- Hand painting: correct or shade in counties by hand in Graphics Studio ------------------
//
// A county map layer's spec can end in `|paint=<lon>,<lat>=<#hex>;…`: those counties (keyed by
// their centre) are filled with the painted colour instead of the data's. Stored in the graphic,
// so a correction stays in saves, exports and on air.

/// The spec without its painting, and the painted (centre, colour) pairs.
pub fn split_paint(spec: &str) -> (&str, Vec<((f64, f64), String)>) {
    let Some((base, rest)) = spec.split_once("|paint=") else { return (spec, Vec::new()) };
    let paints = rest
        .split(';')
        .filter_map(|entry| {
            let (at, color) = entry.split_once('=')?;
            let (lon, lat) = at.split_once(',')?;
            Some(((lon.trim().parse().ok()?, lat.trim().parse().ok()?), color.trim().to_string()))
        })
        .collect();
    (base, paints)
}

/// The spec with `centre` painted `color` (None: back to the data).
pub fn set_paint(spec: &str, centre: (f64, f64), color: Option<&str>) -> String {
    let (base, mut paints) = split_paint(spec);
    paints.retain(|(c, _)| !same_centre(*c, centre));
    if let Some(color) = color {
        paints.push((centre, color.to_string()));
    }
    join_paint(base, &paints)
}

/// The spec with every painted county back to the data.
pub fn clear_paint(spec: &str) -> String {
    split_paint(spec).0.to_string()
}

fn join_paint(base: &str, paints: &[((f64, f64), String)]) -> String {
    if paints.is_empty() {
        return base.to_string();
    }
    let list: Vec<String> = paints.iter().map(|((lon, lat), c)| format!("{lon:.3},{lat:.3}={c}")).collect();
    format!("{base}|paint={}", list.join(";"))
}

fn same_centre(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.002 && (a.1 - b.1).abs() < 0.002
}

/// Colours offered for painting this map, with their legend names.
pub fn paint_palette(spec: &str) -> Vec<(&'static str, &'static str)> {
    let base = split_paint(spec).0.trim();
    if base.starts_with("arrival") {
        vec![(ARRIVAL_COLORS[0], "Early window"), (ARRIVAL_COLORS[1], "Middle window"), (ARRIVAL_COLORS[2], "Late window"), (ARRIVAL_NONE, "Little to none")]
    } else if base.starts_with("timing") {
        vec![(TIMING_COLORS[0], "First hour"), (TIMING_COLORS[1], "Second hour"), (TIMING_COLORS[2], "Third hour"), ("#8A8F98", "None")]
    } else {
        // SPC's categorical colours, then none.
        vec![("#C1E9C1", "Thunder"), ("#66A366", "Marginal"), ("#FFE066", "Slight"), ("#FFA366", "Enhanced"), ("#E06666", "Moderate"), ("#EE99EE", "High"), ("#8A8F98", "None")]
    }
}

/// Whether hand painting works on this map (the catalog and winter maps draw their own).
pub fn paintable(spec: &str) -> bool {
    let base = split_paint(spec).0.trim();
    !(base.starts_with("set:") || base.starts_with("winter:") || base.is_empty())
}

/// The centre of the county under (`x`, `y`) in a `w` x `h` map layer (layer pixels).
pub fn county_at(spec: &str, w: f32, h: f32, x: f32, y: f32) -> Option<(f64, f64)> {
    let base = split_paint(spec).0;
    let snap = store().read().ok().and_then(|s| s.clone());
    let home = snap.as_ref().map(|s| s.home).unwrap_or((38.39, -86.93));
    let region = region(home, base.trim().starts_with("wsw").then_some("18"))?;
    let (west, south, east, north) = region.bbox;
    let k = ((south + north) / 2.0).to_radians().cos();
    let (gw, gh) = ((east - west) * k, north - south);
    let pad = 0.04;
    let scale = ((w as f64 * (1.0 - 2.0 * pad)) / gw).min((h as f64 * (1.0 - 2.0 * pad)) / gh);
    let ox = (w as f64 - gw * scale) / 2.0;
    let oy = (h as f64 - gh * scale) / 2.0;
    let lon = west + (x as f64 - ox) / (k * scale);
    let lat = north - (y as f64 - oy) / scale;
    region
        .counties
        .iter()
        .find(|(rings, _)| rings.iter().filter(|r| inside(r, lon, lat)).count() % 2 == 1)
        .map(|(_, centre)| *centre)
}

/// "7A" / "12P" (or "07:00" on a 24-hour clock).
fn hour_label(t: chrono::DateTime<chrono::Local>, h24: bool) -> String {
    use chrono::Timelike;
    if h24 {
        return t.format("%H:%M").to_string();
    }
    let h = t.hour();
    format!("{}{}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "A" } else { "P" })
}

/// Three equal whole-hour windows from the earliest to the latest arrival: (start, end, window
/// length in seconds, window per county). None when nothing arrives.
fn bin_arrivals(times: &[Option<i64>]) -> Option<(i64, i64, i64, Vec<Option<u8>>)> {
    let lo = times.iter().flatten().min().copied()?;
    let hi = times.iter().flatten().max().copied()?;
    let lo = lo - lo.rem_euclid(3600);
    let hi = hi - hi.rem_euclid(3600) + 3600;
    let step = (((hi - lo) / 3600 + 2) / 3 * 3600).max(3600);
    let county = times.iter().map(|t| t.map(|t| ((t - lo) / step).min(2) as u8)).collect();
    Some((lo, hi, step, county))
}

/// Points checked across a county (degrees from its centre, lat / lon): the centre and eight
/// around it, about 10-13 km out (a county is roughly 30-40 km across here).
const ARRIVAL_PROBES: [(f64, f64); 9] = [(0.0, 0.0), (0.1, 0.0), (-0.1, 0.0), (0.0, 0.13), (0.0, -0.13), (0.07, 0.09), (0.07, -0.09), (-0.07, 0.09), (-0.07, -0.09)];

/// A county the model misses while at least 4 of its 5 nearest neighbours (within ~70 km) have
/// an arrival is a gap in a coarse grid, not a real dry spot: give it the latest of theirs (the
/// cautious time). Only holes are filled; the edge of the snow stays where the model puts it.
fn fill_arrival_holes(centres: &[(f64, f64)], times: &mut [Option<i64>]) {
    let before = times.to_vec();
    for (i, &(lon, lat)) in centres.iter().enumerate() {
        if before[i].is_some() {
            continue;
        }
        let k = lat.to_radians().cos();
        let mut near: Vec<(f64, Option<i64>)> = centres
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(j, &(x, y))| ((((x - lon) * k).powi(2) + (y - lat).powi(2)).sqrt(), before[j]))
            .filter(|(d, _)| *d < 0.65)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(5);
        let with: Vec<i64> = near.iter().filter_map(|(_, t)| *t).collect();
        // Five neighbours near enough (a county on the map's edge has fewer) and 4+ of them wet.
        if near.len() == 5 && with.len() >= 4 {
            times[i] = with.iter().max().copied();
        }
    }
}

/// Bin each county's first arrival into three windows from the first model loop (HRRR, then
/// NBM, then GFS) that covers home and shows it.
fn compute_arrival(data: &WxSnapshot, home: (f64, f64), snow: bool, h24: bool) -> Option<Arrival> {
    use crate::futurecast::Source;
    use chrono::TimeZone;
    let region = region(home, None)?;
    let now = chrono::Utc::now().timestamp();
    let view = crate::config::GeoView { lat: home.0, lon: home.1, zoom: 7.0 };
    let mut first_covering: Option<&'static str> = None;
    for source in [Source::Hrrr, Source::Nbm, Source::Gfs] {
        let Some(model) = data.model(source).filter(|m| m.region.covers(view)) else { continue };
        first_covering.get_or_insert(source.label());
        // Counties inside the snow were left unshaded. One point per county (its centre)
        // can fall between a coarse model's (GFS ~25 km) cells with snow: check points across
        // the county and take the earliest, then fill a lone hole whose neighbours all have it.
        let mut times: Vec<Option<i64>> = region
            .counties
            .iter()
            .map(|(_, (lon, lat))| ARRIVAL_PROBES.iter().filter_map(|(dlat, dlon)| model.first_arrival(lat + dlat, lon + dlon, now - 1800, snow, 0.01)).min())
            .collect();
        let centres: Vec<(f64, f64)> = region.counties.iter().map(|(_, c)| *c).collect();
        fill_arrival_holes(&centres, &mut times);
        let Some((lo, hi, step, county)) = bin_arrivals(&times) else { continue };
        let local = |t: i64| chrono::Local.timestamp_opt(t, 0).single();
        let first_day = local(lo).map(|t| t.date_naive());
        let labels = std::array::from_fn(|i| {
            let (a, b) = (lo + step * i as i64, if i == 2 { hi.max(lo + step * 3) } else { lo + step * (i as i64 + 1) });
            match (local(a), local(b)) {
                (Some(a), Some(b)) => {
                    let day = if Some(a.date_naive()) != first_day { format!("{} ", a.format("%a")) } else { String::new() };
                    format!("{day}{}-{}", hour_label(a, h24), hour_label(b, h24))
                }
                _ => String::new(),
            }
        });
        let date = first_day.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
        return Some(Arrival { model: source.label(), county, labels, date });
    }
    // A model covers home but shows nothing: every county "little to none".
    first_covering.map(|model| Arrival { model, county: vec![None; region.counties.len()], ..Arrival::default() })
}

/// The arrival map's legend and source for bindings (`arrival.snow.band1`…).
pub fn arrival_info(snow: bool) -> Option<Arrival> {
    store().read().ok()?.as_ref()?.arrival[snow as usize].as_deref().cloned()
}

fn store() -> &'static RwLock<Option<Arc<Snapshot>>> {
    static S: OnceLock<RwLock<Option<Arc<Snapshot>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

const HAZARDS: [&str; 5] = ["categorical", "tornado", "wind", "hail", "flood"];

/// Keep the outlooks for risk map layers (called whenever graphics bindings are built; copies
/// only when the data changed).
pub fn remember(data: &WxSnapshot, settings: &Settings) {
    // Model runs are part of the key: the arrival maps follow a new run.
    let runs = data.models.iter().flatten().fold(0i64, |k, m| k.rotate_left(7) ^ m.run ^ m.fetched_at);
    let key = (data.updated_at.map(|t| t.timestamp()).unwrap_or(0) ^ (settings.home.lat * 1e4) as i64 ^ runs, data.spc.len() * 1000 + data.cells.len());
    if store().read().ok().and_then(|s| s.as_ref().map(|s| (s.key, s.sig_hatch))) == Some((key, settings.spc_sig_hatch)) {
        return;
    }
    let layers = (0..3)
        .map(|i| {
            let day = data.spc.iter().find(|d| d.day as usize == i + 1);
            let get = |k: &str| day.map(|d| d.areas(k).to_vec()).unwrap_or_default();
            [get("categorical"), get("tornado"), get("wind"), get("hail"), data.ero[i].clone()]
        })
        .collect();
    if let Ok(mut s) = store().write() {
        let cells = data
            .cells
            .iter()
            .filter(|c| c.intensity.level >= 2)
            .filter_map(|c| c.motion.as_ref().filter(|m| m.speed_kmh >= 8.0).map(|m| (c.lat, c.lon, m.heading_deg, m.speed_kmh)))
            .collect();
        let cells_at = data.updated_at.map(|t| t.timestamp()).unwrap_or_else(|| chrono::Utc::now().timestamp());
        let home = (settings.home.lat, settings.home.lon);
        let arrival = [false, true].map(|snow| compute_arrival(data, home, snow, settings.clock_24h).map(Arc::new));
        *s = Some(Arc::new(Snapshot { key, home, layers, cells, cells_at, sig_hatch: settings.spc_sig_hatch, arrival }));
    }
}

/// (hazard index, day index) from a layer spec.
fn parse_spec(spec: &str) -> (usize, usize) {
    let (hazard, day) = spec.trim().split_once(':').unwrap_or((spec.trim(), "1"));
    let h = HAZARDS.iter().position(|k| k.eq_ignore_ascii_case(hazard.trim())).unwrap_or(0);
    let d = day.trim().parse::<usize>().unwrap_or(1).clamp(1, 3) - 1;
    (h, d)
}

fn inside(ring: &[(f64, f64)], lon: f64, lat: f64) -> bool {
    let mut c = false;
    let mut j = ring.len().saturating_sub(1);
    for i in 0..ring.len() {
        let (xi, yi) = ring[i];
        let (xj, yj) = ring[j];
        if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() < 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Color::from_rgba8(v(0)?, v(2)?, v(4)?, 255))
}

/// The colour for a point: the highest-ranked (drawn last) area containing it.
fn color_at(areas: &[SpcArea], lon: f64, lat: f64) -> Option<Color> {
    areas
        .iter()
        .filter(|a| !a.is_intensity())
        .filter(|a| a.rings.iter().any(|r| inside(r, lon, lat)))
        .max_by_key(|a| a.rank)
        .and_then(|a| parse_hex(&a.fill))
}

struct Region {
    counties: Vec<(Vec<Vec<(f64, f64)>>, (f64, f64))>,
    /// (west, south, east, north) shown; counties crossing it are cut at its edge.
    bbox: (f64, f64, f64, f64),
    /// Towns by importance: the home county's first, then the largest, kept apart.
    towns: Vec<(String, f64, f64)>,
    /// Index into `counties` of the county containing home.
    home_county: Option<usize>,
    /// The state the map is limited to (whole-state maps): draws no state lines.
    whole_state: bool,
}

/// Counties whose centre is within ~70 miles of home, or every county of one state (state FIPS
/// in `state`); cached.
fn region(home: (f64, f64), state: Option<&str>) -> Option<Arc<Region>> {
    static CACHE: OnceLock<RwLock<Option<((i64, i64), Arc<Region>)>>> = OnceLock::new();
    static STATE_CACHE: OnceLock<RwLock<Option<(String, Arc<Region>)>>> = OnceLock::new();
    if let Some(st) = state {
        let slot = STATE_CACHE.get_or_init(Default::default);
        if let Some((k, r)) = slot.read().ok()?.as_ref() {
            if k == st {
                return Some(r.clone());
            }
        }
        let r = build_region(|c| c.state == st, None, None)?;
        if let Ok(mut w) = slot.write() {
            *w = Some((st.to_string(), r.clone()));
        }
        return Some(r);
    }
    let slot = CACHE.get_or_init(Default::default);
    let key = ((home.0 * 100.0) as i64, (home.1 * 100.0) as i64);
    if let Some((k, r)) = slot.read().ok()?.as_ref() {
        if *k == key {
            return Some(r.clone());
        }
    }
    // A rectangle around home (about 175 × 175 miles, 16:9 friendly): whole counties are drawn
    // and cut at its edge, instead of a ragged circle of whole counties (CWXB-75).
    let (dlat, dlon) = (1.25, 1.25 / home.0.to_radians().cos() * 1.25);
    let rect = (home.1 - dlon, home.0 - dlat, home.1 + dlon, home.0 + dlat);
    let r = build_region(
        |c| {
            let b = c.rings.iter().flatten().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, (lon, lat)| (b.0.min(*lon), b.1.min(*lat), b.2.max(*lon), b.3.max(*lat)));
            b.0 < rect.2 && b.2 > rect.0 && b.1 < rect.3 && b.3 > rect.1
        },
        Some(rect),
        Some(home),
    )?;
    if let Ok(mut w) = slot.write() {
        *w = Some((key, r.clone()));
    }
    Some(r)
}

/// A map shaded pixel by pixel from a NOAA grid: a chance map (CWXB-234) or an MRMS map.
enum Shaded {
    Chance(crate::gfx::chance_map::ChanceSpec),
    Mrms(crate::gfx::mrms_map::Product),
}

impl Shaded {
    fn parse(spec: &str) -> Option<Self> {
        crate::gfx::chance_map::parse(spec).map(Shaded::Chance).or_else(|| crate::gfx::mrms_map::Product::parse(spec).map(Shaded::Mrms))
    }

    fn lookup(&self, bbox: (f64, f64, f64, f64)) -> crate::gfx::chance_map::Lookup {
        match self {
            Shaded::Chance(c) => crate::gfx::chance_map::lookup(c, bbox),
            Shaded::Mrms(p) => crate::gfx::mrms_map::lookup(*p, bbox),
        }
    }

    fn colors(&self) -> Vec<&'static str> {
        match self {
            Shaded::Chance(c) => c.kind.colors().to_vec(),
            Shaded::Mrms(p) => p.colors().to_vec(),
        }
    }

    fn band(&self, v: f32) -> Option<usize> {
        match self {
            Shaded::Chance(_) => crate::gfx::chance_map::band(v),
            Shaded::Mrms(p) => p.band(v),
        }
    }

    /// The value on a town's tag ("" for none).
    fn label(&self, v: f32) -> String {
        match self {
            Shaded::Chance(_) => crate::gfx::chance_map::percent_label(v),
            Shaded::Mrms(p) => p.value_label(v),
        }
    }

    fn empty_note(&self) -> String {
        match self {
            Shaded::Chance(c) => format!("Under 10% chance of {}+ here", c.amount()),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Hail) => "No hail detected in the past 24 hours".into(),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Rotation) => "No notable rotation in the past 24 hours".into(),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Rain(h)) => format!("Under 0.1\" of rain in the past {h} hours"),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Obs(crate::gfx::nws_precip::Period::MonthToDate)) => "Under 0.25\" of rain so far this month".into(),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Obs(crate::gfx::nws_precip::Period::Days(n))) if *n <= 3 => format!("Under 0.1\" of rain in the past {n} days"),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Obs(crate::gfx::nws_precip::Period::Days(n))) => format!("Under 0.25\" of rain in the past {n} days"),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Coverage) => "Radar sees low everywhere here".into(),
            Shaded::Mrms(crate::gfx::mrms_map::Product::Qpf7) => "Under 0.25\" of rain expected in the next 7 days".into(),
        }
    }
}

/// The (west, south, east, north) box the home map shows (chance maps fetch data for it).
pub fn region_bbox(home: (f64, f64)) -> Option<(f64, f64, f64, f64)> {
    region(home, None).map(|r| r.bbox)
}

fn centre_of(rings: &[Vec<(f64, f64)>]) -> (f64, f64) {
    let n = rings.iter().map(|r| r.len()).sum::<usize>().max(1) as f64;
    let (sx, sy) = rings.iter().flatten().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    (sx / n, sy / n)
}

/// `rect`: show exactly this box (counties cut at its edge); `None` fits the counties kept.
/// `home`: (lat, lon) to mark the home county and put its towns first.
fn build_region(keep: impl Fn(&crate::map::boundaries::County) -> bool, rect: Option<(f64, f64, f64, f64)>, home: Option<(f64, f64)>) -> Option<Arc<Region>> {
    let all = crate::map::boundaries::counties_named()?;
    let mut counties = Vec::new();
    let mut bbox = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut home_county = None;
    for c in all.iter() {
        if !keep(c) {
            continue;
        }
        let centre = centre_of(&c.rings);
        for (lon, lat) in c.rings.iter().flatten() {
            bbox = (bbox.0.min(*lon), bbox.1.min(*lat), bbox.2.max(*lon), bbox.3.max(*lat));
        }
        if let Some((hlat, hlon)) = home {
            if home_county.is_none() && c.rings.iter().any(|r| inside(r, hlon, hlat)) {
                home_county = Some(counties.len());
            }
        }
        counties.push((c.rings.clone(), centre));
    }
    if counties.is_empty() {
        return None;
    }
    let bbox = rect.unwrap_or(bbox);
    let mut towns: Vec<_> = crate::places::in_box(bbox.1 + 0.12, bbox.3 - 0.12, bbox.0 + 0.18, bbox.2 - 0.18);
    // Real places have populations; the built-in list (before the full one downloads) has none,
    // and filtering on it left the map with no town names at all.
    if towns.iter().any(|p| p.population > 0) {
        towns.retain(|p| p.population > 0);
    }
    // The home county's towns first (Jasper, Huntingburg…), then the largest.
    let in_home = |lon: f64, lat: f64| home_county.is_some_and(|i| counties[i].0.iter().any(|r: &Vec<(f64, f64)>| inside(r, lon, lat)));
    towns.sort_by(|a, b| in_home(b.lon, b.lat).cmp(&in_home(a.lon, a.lat)).then(b.population.cmp(&a.population)));
    // Keep towns apart so their labels don't collide; up to 8 (the draw picks how many fit).
    let mut picked: Vec<(String, f64, f64)> = Vec::new();
    // At most two from the home county (close together is fine there); the rest spread out.
    let mut from_home = 0;
    for t in towns {
        if picked.len() >= 8 {
            break;
        }
        let home_town = in_home(t.lon, t.lat);
        if home_town && from_home >= 2 {
            continue;
        }
        let gap = if home_town { 20.0 } else { 55.0 };
        if picked.iter().all(|p| crate::map::geo::haversine_km(p.2, p.1, t.lat, t.lon) > gap) {
            from_home += home_town as usize;
            picked.push((t.name.clone(), t.lon, t.lat));
        }
    }
    Some(Arc::new(Region { counties, bbox, towns: picked, home_county, whole_state: rect.is_none() }))
}

/// Indiana's Winter Storm Warning snow amounts (inches in 12 h): 6 across the northern third,
/// 4 in far south and southeast Indiana, 5 in between (NWS Indianapolis). The bands follow
/// county centres, so border counties are approximate.
pub fn wsw_inches(lon: f64, lat: f64) -> u8 {
    if lat >= 40.45 {
        6
    } else if lat < 38.75 || (lat < 39.35 && lon > -85.75) {
        4
    } else {
        5
    }
}

/// Hours until the first moving storm passes within ~12 miles of a point (None: none in 3 h).
fn arrival_hours(cells: &[(f64, f64, f64, f64)], lon: f64, lat: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for &(clat, clon, heading, kmh) in cells {
        let d = crate::map::geo::haversine_km(clat, clon, lat, lon);
        let bearing = crate::map::geo::bearing_deg(clat, clon, lat, lon);
        let off = (bearing - heading).to_radians();
        let along = d * off.cos();
        let cross = (d * off.sin()).abs();
        if along < -10.0 || cross > 20.0 {
            continue;
        }
        let hours = along.max(0.0) / kmh;
        if hours <= 3.0 {
            best = Some(best.map_or(hours, |b: f64| b.min(hours)));
        }
    }
    best
}

/// Storm timing bands: within 1 h, 1-2 h, 2-3 h.
pub const TIMING_COLORS: [&str; 3] = ["#E8473B", "#F7961E", "#F2D21E"];

pub const WSW_COLORS: [(u8, &str); 3] = [(6, "#3D7DD8"), (5, "#7FB2F0"), (4, "#C9E0FA")];

/// Black diagonal hatching inside `path` (layer coordinates), clipped to `mask`. Lines follow
/// x + y = constant on a shared spacing, so neighbouring hatched counties line up as one area.
#[allow(clippy::too_many_arguments)]
fn hatch(pm: &mut Pixmap, path: &tiny_skia::Path, local: Transform, mask: Option<&Mask>, w: f32, line_w: f32, color: Color, level: u8) -> bool {
    let mut clip = match mask {
        Some(m) => m.clone(),
        None => {
            let Some(mut m) = Mask::new(pm.width(), pm.height()) else { return false };
            let Some(full) = Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) else { return false };
            m.fill_path(&PathBuilder::from_rect(full), FillRule::Winding, false, Transform::identity());
            m
        }
    };
    clip.intersect_path(path, FillRule::EvenOdd, true, local);
    let b = path.bounds();
    let spacing = (w / 70.0).max(6.0) * if level >= 2 { 0.6 } else { 1.0 };
    let mut pb = PathBuilder::new();
    let mut c = ((b.left() + b.top()) / spacing).floor() * spacing;
    while c <= b.right() + b.bottom() {
        pb.move_to(c - b.bottom(), b.bottom());
        pb.line_to(c - b.top(), b.top());
        c += spacing;
    }
    if level >= 3 {
        // Cross-hatch: lines along x - y = constant too.
        let mut c = ((b.left() - b.bottom()) / spacing).floor() * spacing;
        while c <= b.right() - b.top() {
            pb.move_to(c + b.top(), b.top());
            pb.line_to(c + b.bottom(), b.bottom());
            c += spacing;
        }
    }
    let Some(lines) = pb.finish() else { return false };
    let stroke = Stroke { width: line_w * 1.3, ..Stroke::default() };
    pm.stroke_path(&lines, &paint(color), &stroke, local, Some(&clip));
    true
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

/// Draw the risk map for `spec` into a `w` x `h` layer.
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, glyphs: &mut GlyphCache, local: Transform, mask: Option<&Mask>, w: f32, h: f32, spec: &str, opacity: f32, font: &str) {
    let alpha = |c: Color, a: f32| {
        let mut c = c;
        c.set_alpha((c.alpha() * a * opacity).clamp(0.0, 1.0));
        c
    };
    // Hand-painted counties (corrections) are drawn over the data's colour.
    let (spec, paints) = split_paint(spec);
    // Catalog sets (gfx::sets) draw their own maps.
    if spec.trim().starts_with("set:") && crate::gfx::sets::draw_map(pm, glyphs, local, mask, w, h, spec.trim(), opacity, font) {
        return;
    }
    if crate::gfx::history_set::draw_map(pm, glyphs, local, mask, w, h, spec, opacity, font) || crate::gfx::explain_set::draw_map(pm, glyphs, local, mask, w, h, spec, opacity, font) {
        return;
    }
    if let Some(id) = spec.trim().strip_prefix("winter:") {
        crate::gfx::winter_map::draw(pm, glyphs, local, mask, w, h, id, opacity, font);
        return;
    }
    let snap = store().read().ok().and_then(|s| s.clone());
    let home = snap.as_ref().map(|s| s.home).unwrap_or((38.39, -86.93));
    let wsw = spec.trim().starts_with("wsw");
    let timing = spec.trim().starts_with("timing");
    // "arrival" (any precipitation) or "arrival:snow" (CWXB-233).
    let arrival = spec.trim().strip_prefix("arrival").map(|rest| rest.contains("snow"));
    let arrival_map = arrival.and_then(|snow| snap.as_ref().and_then(|s| s.arrival[snow as usize].clone()));
    // "chance:snow:2:72" (CWXB-234): shaded by NOAA's chance of more than the amount.
    let chance = Shaded::parse(spec);
    let Some(region) = region(home, wsw.then_some("18")) else {
        // Counties not downloaded yet (first run): a neutral placeholder.
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
            pm.fill_rect(rect, &paint(alpha(Color::from_rgba8(60, 66, 78, 255), 1.0)), local, mask);
        }
        return;
    };
    let (h_i, d_i) = parse_spec(spec);
    let areas: &[SpcArea] = snap.as_ref().and_then(|s| s.layers.get(d_i)).map(|l| l[h_i].as_slice()).unwrap_or(&[]);

    // Fit the region's box into the layer, keeping its shape (longitude shrinks with latitude).
    let (west, south, east, north) = region.bbox;
    let k = ((south + north) / 2.0).to_radians().cos();
    let (gw, gh) = ((east - west) * k, north - south);
    let pad = 0.04;
    let scale = ((w as f64 * (1.0 - 2.0 * pad)) / gw).min((h as f64 * (1.0 - 2.0 * pad)) / gh);
    let ox = (w as f64 - gw * scale) / 2.0;
    let oy = (h as f64 - gh * scale) / 2.0;
    let to = |lon: f64, lat: f64| -> (f32, f32) { ((ox + (lon - west) * k * scale) as f32, (oy + (north - lat) * scale) as f32) };

    let none = Color::from_rgba8(138, 143, 152, 255);
    let line = Color::from_rgba8(24, 28, 36, 255);
    let line_w = (w / 520.0).clamp(1.0, 3.0);
    // Counties crossing the box are cut at its edge: a clean rectangle, not a ragged cut-out.
    let clip = Rect::from_xywh(ox as f32, oy as f32, (gw * scale) as f32, (gh * scale) as f32)
        .and_then(|r| {
            let mut m = match mask {
                Some(m) => m.clone(),
                None => {
                    let mut m = Mask::new(pm.width(), pm.height())?;
                    m.fill_path(&PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32)?), FillRule::Winding, false, Transform::identity());
                    m
                }
            };
            m.intersect_path(&PathBuilder::from_rect(r), FillRule::Winding, true, local);
            Some(m)
        });
    let mask = if region.whole_state { mask } else { clip.as_ref().or(mask) };
    let mut shaded = false;
    // SPC "significant severe" areas (hatched on the SPC's own tornado / wind / hail maps):
    // counties whose centre is inside one get black diagonal hatching over their fill.
    let sig: Vec<&SpcArea> = if snap.as_ref().is_some_and(|s| s.sig_hatch) && (1..=3).contains(&h_i) && !timing && !wsw {
        areas.iter().filter(|a| a.is_intensity()).collect()
    } else {
        Vec::new()
    };
    let mut hatched = false;
    for (county_index, (rings, (clon, clat))) in region.counties.iter().enumerate() {
        let mut pb = PathBuilder::new();
        for ring in rings {
            let mut first = true;
            for &(lon, lat) in ring {
                let (x, y) = to(lon, lat);
                if first {
                    pb.move_to(x, y);
                    first = false;
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
        }
        let Some(path) = pb.finish() else { continue };
        let fill = if chance.is_some() {
            // The chance shading goes over this base after the counties are drawn.
            none
        } else if arrival.is_some() {
            arrival_map
                .as_ref()
                .and_then(|a| a.county.get(county_index).copied().flatten())
                .and_then(|w| ARRIVAL_COLORS.get(w as usize))
                .and_then(|c| parse_hex(c))
                .unwrap_or_else(|| if arrival_map.is_some() { parse_hex(ARRIVAL_NONE).unwrap_or(none) } else { none })
        } else if timing {
            let elapsed = snap.as_ref().map(|s| (chrono::Utc::now().timestamp() - s.cells_at).max(0) as f64 / 3600.0).unwrap_or(0.0);
            snap.as_ref()
                .and_then(|s| arrival_hours(&s.cells, *clon, *clat))
                .map(|h| (h - elapsed).max(0.0))
                .and_then(|h| TIMING_COLORS.get((h.floor() as usize).min(2)))
                .and_then(|c| parse_hex(c))
                .unwrap_or(none)
        } else if wsw {
            let inches = wsw_inches(*clon, *clat);
            WSW_COLORS.iter().find(|(i, _)| *i == inches).and_then(|(_, c)| parse_hex(c)).unwrap_or(none)
        } else {
            color_at(areas, *clon, *clat).unwrap_or(none)
        };
        let fill = paints.iter().find(|(c, _)| same_centre(*c, (*clon, *clat))).and_then(|(_, hex)| parse_hex(hex)).unwrap_or(fill);
        shaded |= fill != none;
        pm.fill_path(&path, &paint(alpha(fill, 1.0)), FillRule::EvenOdd, local, mask);
        let mut s = Stroke::default();
        s.width = line_w;
        pm.stroke_path(&path, &paint(alpha(line, 0.9)), &s, local, mask);
        // Highest intensity group over the county centre: CIG2 hatches denser, CIG3 cross-hatches.
        let level = sig.iter().filter(|a| a.rings.iter().any(|r| inside(r, *clon, *clat))).filter_map(|a| a.intensity()).max();
        if let Some(level) = level {
            hatched |= hatch(pm, &path, local, mask, w, line_w, alpha(Color::from_rgba8(8, 10, 14, 255), 0.85), level);
        }
    }
    if hatched {
        // The key: what the hatching means for this hazard.
        let what = match HAZARDS.get(h_i) { Some(&"tornado") => "EF2+ tornadoes", Some(&"wind") => "75 mph+ gusts", _ => "2 in+ hail" };
        // Inside the drawn map (the layer box can be wider or taller than the map), bottom left,
        // sized to the map and shortened until it fits: four small maps side by side each keep
        // their key inside their own map.
        let (mx, my, mw, mh) = (ox as f32, oy as f32, (gw * scale) as f32, (gh * scale) as f32);
        let sx = local.sx.abs().max(0.01);
        let size = (mw * 0.05).clamp(9.0, 28.0) * sx;
        let mut st = TextStyle { family: font.to_string(), weight: Weight::Bold, size, color: Color::WHITE, letter_spacing: 0.0 };
        let room = mw * 0.92 * sx - size * 0.8;
        let options = [format!("Hatched: significant severe ({what})"), "Hatched: significant severe".to_string(), "Hatched: significant".to_string()];
        let text = options.iter().find(|t| measure(t, &st) <= room).cloned().unwrap_or_else(|| {
            st.size = (size * room / measure(&options[2], &st).max(1.0)).max(7.0);
            options[2].clone()
        });
        let size = st.size;
        let tw = measure(&text, &st);
        let (x, y) = (local.tx + (mx + mw * 0.03) * local.sx, local.ty + (my + mh) * local.sy - size * 0.55);
        if let Some(path) = crate::gfx::render::rounded_rect(x - size * 0.4, y - size * 1.05, tw + size * 0.8, size * 1.4, size * 0.25) {
            pm.fill_path(&path, &paint(alpha(Color::from_rgba8(8, 10, 14, 225), 1.0)), FillRule::Winding, Transform::identity(), None);
        }
        draw_line(pm, glyphs, &text, x, y - size * 0.05, &st, opacity, None);
    }

    let path_of = |rings: &[Vec<(f64, f64)>]| {
        let mut pb = PathBuilder::new();
        for ring in rings {
            for (i, &(lon, lat)) in ring.iter().enumerate() {
                let (x, y) = to(lon, lat);
                if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
            }
            pb.close();
        }
        pb.finish()
    };
    // Chance maps: shade each pixel by its 10% band, then put the county lines back on top.
    let mut chance_note: Option<String> = None;
    let mut chance_field = None;
    if let Some(c) = &chance {
        match c.lookup(region.bbox) {
            crate::gfx::chance_map::Lookup::Ready(f) => {
                let colors: Vec<Color> = c.colors().iter().filter_map(|h| parse_hex(h)).collect();
                let (mx, my, mw, mh) = (ox as f32, oy as f32, (gw * scale) as f32, (gh * scale) as f32);
                let (sx, sy) = (local.sx.abs().max(0.01), local.sy.abs().max(0.01));
                let (dx0, dy0) = ((local.tx + mx * local.sx).floor(), (local.ty + my * local.sy).floor());
                let (dw, dh) = ((mw * sx).ceil() as u32 + 1, (mh * sy).ceil() as u32 + 1);
                let mut any = false;
                if let Some(mut img) = Pixmap::new(dw.max(1), dh.max(1)) {
                    let width = img.width() as usize;
                    let pixels = img.pixels_mut();
                    for py in 0..dh as usize {
                        let ly = (dy0 + py as f32 + 0.5 - local.ty) / local.sy;
                        let lat = north - (ly as f64 - oy) / scale;
                        for px in 0..dw as usize {
                            let lx = (dx0 + px as f32 + 0.5 - local.tx) / local.sx;
                            let lon = west + (lx as f64 - ox) / (k * scale);
                            if let Some(b) = f.at(lon, lat).and_then(|v| c.band(v)) {
                                any = true;
                                pixels[py * width + px] = alpha(colors[b], 1.0).premultiply().to_color_u8();
                            }
                        }
                    }
                    pm.draw_pixmap(dx0 as i32, dy0 as i32, img.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), mask);
                }
                let s = Stroke { width: line_w, ..Stroke::default() };
                for (rings, _) in &region.counties {
                    if let Some(path) = path_of(rings) {
                        pm.stroke_path(&path, &paint(alpha(line, 0.7)), &s, local, mask);
                    }
                }
                if !any {
                    chance_note = Some(c.empty_note());
                }
                chance_field = Some(f);
            }
            crate::gfx::chance_map::Lookup::Loading => chance_note = Some("Loading NOAA data…".into()),
            crate::gfx::chance_map::Lookup::Failed(e) => chance_note = Some(e),
        }
    }
    // State lines, thicker than county lines, so Indiana and Kentucky read apart.
    if !region.whole_state {
        let rings = crate::map::boundaries::state_rings();
        let near: Vec<Vec<(f64, f64)>> = rings
            .into_iter()
            .filter(|r| r.iter().any(|(lon, lat)| *lon > west - 1.0 && *lon < east + 1.0 && *lat > south - 1.0 && *lat < north + 1.0))
            .collect();
        if let Some(path) = path_of(&near) {
            let s = Stroke { width: line_w * 2.6, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
            pm.stroke_path(&path, &paint(alpha(Color::from_rgba8(10, 12, 16, 255), 1.0)), &s, local, mask);
        }
    }
    // Home county: a bright outline so viewers find themselves.
    if let Some(path) = region.home_county.and_then(|i| path_of(&region.counties[i].0)) {
        let s = Stroke { width: line_w * 3.2, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
        pm.stroke_path(&path, &paint(alpha(Color::from_rgba8(10, 12, 16, 255), 0.9)), &Stroke { width: line_w * 5.0, ..s.clone() }, local, mask);
        pm.stroke_path(&path, &paint(alpha(Color::WHITE, 1.0)), &s, local, mask);
    }
    // Nothing to shade on a severe map: say so on the map instead of a bare grey region.
    if (!shaded && !timing && !wsw && chance.is_none()) || chance_note.is_some() {
        // Inside the drawn map, near its top, sized to the map (the layer box can be bigger than the
        // map: on four small maps side by side this floated above the map and past its edges).
        let (mx, my, mw, mh) = (ox as f32, oy as f32, (gw * scale) as f32, (gh * scale) as f32);
        let sx = local.sx.abs().max(0.01);
        let mut st = TextStyle { family: font.to_string(), weight: Weight::Bold, size: (mw * 0.065).clamp(10.0, 44.0) * sx, color: Color::WHITE, letter_spacing: 0.0 };
        // The flooding-rain map (WPC) isn't about storms.
        let options: [&str; 2] = if let Some(note) = chance_note.as_deref() {
            [note, note]
        } else if HAZARDS.get(h_i) == Some(&"flood") {
            ["No flooding rain expected", "No flooding rain"]
        } else {
            ["No severe storms expected", "No severe storms"]
        };
        let room = mw * 0.9 * sx - st.size * 1.2;
        let text = if measure(options[0], &st) <= room { options[0] } else { options[1] };
        if measure(text, &st) > room {
            st.size = (st.size * room / measure(text, &st).max(1.0)).max(8.0);
        }
        let size = st.size;
        let tw = measure(text, &st);
        let (cx, cy) = (local.tx + (mx + mw / 2.0) * local.sx, local.ty + (my + mh * 0.16) * local.sy);
        if let Some(path) = crate::gfx::render::rounded_rect(cx - tw / 2.0 - size * 0.6, cy - size * 0.95, tw + size * 1.2, size * 1.5, size * 0.3) {
            pm.fill_path(&path, &paint(alpha(Color::from_rgba8(8, 10, 14, 225), 1.0)), FillRule::Winding, Transform::identity(), None);
        }
        draw_line(pm, glyphs, text, cx - tw / 2.0, cy + size * 0.15, &st, opacity, None);
    }

    // Town tags (black, like broadcast county maps): more on bigger maps.
    let size = (h * 0.055).clamp(12.0, 30.0) * local.sy.abs().max(0.01);
    let st = TextStyle { family: font.to_string(), weight: Weight::Bold, size, color: Color::WHITE, letter_spacing: 0.0 };
    let (ascent, descent) = line_metrics(&st);
    let count = ((w / 160.0) as usize).clamp(3, 8);
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
    for (name, lon, lat) in region.towns.iter().take(count) {
        let (x, y) = to(*lon, *lat);
        // Chance / MRMS maps: each town's value on its tag.
        let text = match (&chance_field, &chance) {
            (Some(f), Some(c)) => {
                let value = f.at(*lon, *lat).map(|v| c.label(v)).unwrap_or_default();
                if value.is_empty() { name.to_uppercase() } else { format!("{} {value}", name.to_uppercase()) }
            }
            _ => name.to_uppercase(),
        };
        let tw = measure(&text, &st);
        let (px, py) = (local.tx + x * local.sx, local.ty + y * local.sy);
        let (bw, bh) = (tw + size * 0.6, ascent + descent + size * 0.35);
        // Skip a tag that would overlap one already placed.
        let b = (px - bw / 2.0, py - bh / 2.0, bw, bh);
        if boxes.iter().any(|o| b.0 < o.0 + o.2 + 4.0 && o.0 < b.0 + b.2 + 4.0 && b.1 < o.1 + o.3 + 4.0 && o.1 < b.1 + b.3 + 4.0) {
            continue;
        }
        boxes.push(b);
        if let Some(rect) = Rect::from_xywh(px - bw / 2.0, py - bh / 2.0, bw, bh) {
            pm.fill_rect(rect, &paint(alpha(Color::from_rgba8(8, 10, 14, 235), 1.0)), Transform::identity(), None);
        }
        draw_line(pm, glyphs, &text, px - tw / 2.0, py - (ascent + descent) / 2.0 + ascent, &st, opacity, None);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn arrival_holes_fill_but_edges_stay() {
        // A 3 x 3 block of counties ~0.4° apart; the middle one missed by the model.
        let mut centres = Vec::new();
        for r in 0..3 {
            for c in 0..3 {
                centres.push((-87.0 + c as f64 * 0.4, 38.0 + r as f64 * 0.4));
            }
        }
        let mut times: Vec<Option<i64>> = (0..9).map(|i| if i == 4 { None } else { Some(1000 + i as i64) }).collect();
        super::fill_arrival_holes(&centres, &mut times);
        assert!(times[4].is_some_and(|t| t >= 1007), "a lone hole takes the latest neighbouring time");
        // The east column dry: an edge, so nothing there is filled.
        let mut times: Vec<Option<i64>> = (0..9).map(|i| if i % 3 == 2 { None } else { Some(1000) }).collect();
        super::fill_arrival_holes(&centres, &mut times);
        assert!(times[2].is_none() && times[5].is_none() && times[8].is_none());
    }

    #[test]
    fn paint_round_trips() {
        let spec = super::set_paint("arrival:snow", (-86.931, 38.402), Some("#3FBF6F"));
        let spec = super::set_paint(&spec, (-87.1, 38.2), Some("#DADDE2"));
        let (base, paints) = super::split_paint(&spec);
        assert_eq!(base, "arrival:snow");
        assert_eq!(paints.len(), 2);
        let spec = super::set_paint(&spec, (-86.931, 38.402), None);
        assert_eq!(super::split_paint(&spec).1.len(), 1);
        assert_eq!(super::clear_paint(&spec), "arrival:snow");
    }

    #[test]
    fn arrival_windows_bin_whole_hours() {
        let h = 3600;
        let base = 1_797_000_000 - 1_797_000_000 % 3600; // on the hour
        let times = [Some(base + 10 * 60), Some(base + 4 * h), Some(base + 8 * h + 59 * 60), None, Some(base + 5 * h)];
        let (lo, hi, step, bins) = super::bin_arrivals(&times).unwrap();
        assert_eq!(lo, base);
        assert_eq!(hi, base + 9 * h);
        assert_eq!(step, 3 * h);
        assert_eq!(bins, vec![Some(0), Some(1), Some(2), None, Some(1)]);
        assert!(super::bin_arrivals(&[None, None]).is_none());
        // Everything within an hour still gives one-hour windows.
        let (_, _, step, bins) = super::bin_arrivals(&[Some(base + 60), Some(base + 120)]).unwrap();
        assert_eq!((step, bins), (h, vec![Some(0), Some(0)]));
    }

    /// Visual check (run with --ignored; writes CWX_ARRIVAL_PNG): the snow arrival graphic with
    /// sample arrival windows (west early, east later, far southeast none).
    #[test]
    #[ignore]
    fn render_arrival_sample() {
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        super::remember(&data, &settings);
        let home = (settings.home.lat, settings.home.lon);
        let region = super::region(home, None).expect("county outlines (run the app once to cache them)");
        let county = region
            .counties
            .iter()
            .map(|(_, (lon, lat))| {
                let d = (lon - home.1) + (home.0 - lat) * 0.6;
                if d > 1.2 { None } else if d < -0.4 { Some(0) } else if d < 0.5 { Some(1) } else { Some(2) }
            })
            .collect();
        let arrival = super::Arrival { model: "HRRR", county, labels: ["7A-12P".into(), "12P-5P".into(), "5P-11P".into()], date: "2026-12-14".into() };
        if let Ok(mut s) = super::store().write() {
            let mut snap = (**s.as_ref().unwrap()).clone();
            snap.arrival[1] = Some(std::sync::Arc::new(arrival));
            *s = Some(std::sync::Arc::new(snap));
        }
        let doc = crate::gfx::templates::build("arrival_snow").expect("template");
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        let path = std::env::var("CWX_ARRIVAL_PNG").unwrap_or_else(|_| "arrival-sample.png".into());
        std::fs::write(path, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
    }

    /// Visual check (run with --ignored; writes CWX_RISKMAP_PNG): the four-map overview for
    /// tomorrow with a hatched significant area on every probability layer.
    #[test]
    #[ignore]
    fn render_sig_hatch_sample() {
        use crate::data::{SpcArea, SpcDay, SpcHazard, WxSnapshot};
        let boxed = |r: f64, dx: f64| {
            let (lat, lon) = (38.2, -86.6 + dx);
            vec![(lon - r * 1.4, lat - r), (lon + r * 1.4, lat - r), (lon + r * 1.4, lat + r), (lon - r * 1.4, lat + r), (lon - r * 1.4, lat - r)]
        };
        let area = |label: &str, rank: i32, fill: &str, r: f64, dx: f64| SpcArea { label: label.into(), rank, fill: fill.into(), rings: vec![boxed(r, dx)], ..Default::default() };
        let hazard = |key: &str, pcts: &[(&str, &str)]| SpcHazard {
            key: key.into(),
            label: key.into(),
            areas: pcts.iter().enumerate().map(|(i, (l, f))| area(l, i as i32 + 1, f, 2.0 - i as f64 * 0.6, 0.0)).chain([area("SIGN", 99, "#000000", 0.55, 0.3)]).collect(),
        };
        let mut data = WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        let day = SpcDay {
            day: 2,
            label: "Tomorrow".into(),
            categorical: vec![area("MRGL", 2, "#66A366", 2.0, 0.0), area("SLGT", 3, "#FFE066", 1.0, 0.0)],
            probabilities: vec![
                hazard("tornado", &[("0.02", "#008B00"), ("0.05", "#8B4726"), ("0.10", "#FFC800")]),
                hazard("wind", &[("0.05", "#8B4726"), ("0.15", "#FFC800"), ("0.30", "#FF0000")]),
                hazard("hail", &[("0.05", "#8B4726"), ("0.15", "#FFC800"), ("0.30", "#FF0000")]),
            ],
        };
        data.spc = vec![SpcDay { day: 1, ..day.clone() }, day];
        let settings = crate::config::Settings::default();
        let doc = crate::gfx::templates::build("risks_overview_tomorrow").expect("template");
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        let path = std::env::var("CWX_RISKMAP_PNG").unwrap_or_else(|_| "riskmap-sig.png".into());
        std::fs::write(path, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
    }

    /// SPC intensity files: CIG groups and legacy SIGN areas are kept, empty days give nothing.
    #[test]
    fn spc_intensity_files_parse() {
        let cig = serde_json::json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"MultiPolygon","coordinates":[[[[-90.0,35.0],[-88.0,35.0],[-88.0,37.0],[-90.0,35.0]]]]},"properties":{"LABEL":"CIG2","LABEL2":"Tornado Conditional Intensity Group 2 Risk"}}]});
        let empty = serde_json::json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"GeometryCollection","geometries":[]},"properties":{"LABEL":"","LABEL2":""}}]});
        let sign = serde_json::json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Polygon","coordinates":[[[-90.0,35.0],[-88.0,35.0],[-88.0,37.0],[-90.0,35.0]]]},"properties":{"LABEL":"SIGN"}}]});
        let a = crate::data::parse_spc_intensity(&cig);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].intensity(), Some(2));
        assert!(crate::data::parse_spc_intensity(&empty).is_empty());
        assert_eq!(crate::data::parse_spc_intensity(&sign)[0].intensity(), Some(1));
        let pct = crate::data::SpcArea { label: "5%".into(), ..Default::default() };
        assert!(!pct.is_intensity());
    }

    /// Live check (run with --ignored; network): pulls the real SPC outlooks the app uses,
    /// prints every hazard layer's intensity areas, and renders tomorrow's four-map overview
    /// centred on the first hatched area to CWX_RISKMAP_PNG.
    #[test]
    #[ignore]
    fn render_live_spc_hatch() {
        let days = crate::net::runtime().block_on(crate::net::spc(crate::config::Settings::default().api_base)).expect("spc");
        let mut centre = None;
        for d in &days {
            for h in &d.probabilities {
                let groups: Vec<String> = h.areas.iter().filter(|a| a.is_intensity()).map(|a| format!("{} ({} rings)", a.label, a.rings.len())).collect();
                println!("day {} {}: {} areas, intensity {:?}", d.day, h.key, h.areas.len(), groups);
                if d.day == 2 && centre.is_none() {
                    if let Some(r) = h.areas.iter().filter(|a| a.is_intensity()).flat_map(|a| a.rings.iter()).max_by_key(|r| r.len()) {
                        let n = r.len() as f64;
                        centre = Some((r.iter().map(|p| p.1).sum::<f64>() / n, r.iter().map(|p| p.0).sum::<f64>() / n));
                    }
                }
            }
        }
        let mut data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        data.spc = days;
        let mut settings = crate::config::Settings::default();
        if let Some((lat, lon)) = centre {
            println!("centre {lat:.2} {lon:.2}");
            settings.home.lat = lat;
            settings.home.lon = lon;
        }
        let doc = crate::gfx::templates::build("risks_overview_tomorrow").expect("template");
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        let path = std::env::var("CWX_RISKMAP_PNG").unwrap_or_else(|_| "riskmap-live.png".into());
        std::fs::write(path, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
    }
}
