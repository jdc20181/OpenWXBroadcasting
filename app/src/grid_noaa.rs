//! The model grid read straight from NOAA's GRIB2 files (GFS 0.25° through the relay's
//! NOMADS filter), with no Open-Meteo. Child module of `grid` so it fills the same layers and
//! every map, graphic and derived field works unchanged.
//!
//! GFS publishes every hour to 120 h and every 3 h after. The grid fetches hourly files for the
//! first day, then every 3 h, then every 6 h, and fills the hours between by linear time
//! interpolation (precipitation by spreading the run total evenly across the gap).

use std::collections::HashMap;

use anyhow::{anyhow, ensure, Context, Result};
use futures_util::{stream, StreamExt};
use grib::{projection::Project, LatLons};

use super::{air_quality, dew_point_f, fill_node, node_points, GridModel, NodeSeries, Var, WxGrid, NX, NY, VARS};

/// Nodes across and down. NOAA has no per-point cost, so this is 16× the Open-Meteo grid.
pub const NOAA_NX: usize = 40;
pub const NOAA_NY: usize = 24;
/// Hourly files for this many hours from now, then 3-hourly to 120 h, then 6-hourly.
const HOURLY_LEADS: i64 = 24;
/// Files downloaded at once. NOMADS blocks addresses that send too many requests a minute.
const PARALLEL: usize = 2;
const RESOLUTION: f64 = 0.25;
const MAX_LEAD: i64 = 384;

/// The GRIB records the grid uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum F {
    T2,
    Rh2,
    U10,
    V10,
    Gust,
    Mslp,
    Cloud,
    /// Precipitation since the run started (the larger of the two APCP records), mm.
    Apcp,
    Rain,
    Freezing,
    Pellets,
    Snow,
    Cape,
    T850,
    T700,
    T500,
    Rh850,
    U850,
    V850,
    U500,
    V500,
    W700,
    Z850,
    Z500,
    ZFreeze,
    SoilT,
    SoilW,
    /// 2 m dew point (ECMWF sends it instead of relative humidity), K.
    Td2,
    /// 10 m wind speed and direction (NBM sends these instead of u / v).
    Wspd10,
    Wdir10,
    /// Most likely precipitation type, WMO code table 4.201 (ECMWF).
    Ptype,
    /// Precipitation over a window that doesn't start at the run (RRFS, GEM, NBM buckets), mm,
    /// and the window's start hour (one value). Turned into run totals before the grid is built.
    ApcpBucket,
    ApcpFrom,
}

/// GRIB originating centres.
const ECMWF: u16 = 98;
const CMC: u16 = 54;

/// Which grid field a GRIB record is, and the factor that brings it to the grid's units, from
/// its centre, discipline, category, number, product template and first fixed surface (type,
/// value). Checked against NOMADS GFS (2026-11-12), RRFS, NBM, NOAA's GEM copy and ECMWF open
/// data files (2026-11-25).
fn classify(centre: u16, discipline: u8, category: u8, number: u8, template: u16, surface: u8, value: f64) -> Option<(F, f32)> {
    let at = |want: f64| (value - want).abs() < 0.5;
    // GEM comes from Environment Canada's ensemble (its control run): one member's records use
    // templates 1 and 11, the ensemble versions of 0 and 8.
    let template = match template {
        1 => 0,
        11 => 8,
        t => t,
    };
    // Time-statistics records (template 8) are used only for precipitation, gusts and GEM's
    // precipitation type; everything else must be instantaneous (NBM also ships ensemble
    // statistics and probabilities, templates 2, 5, 6 and 9).
    let statistic = template == 8;
    if !matches!(template, 0 | 8) {
        return None;
    }
    let kind = match (discipline, category, number) {
        (0, 1, 8) if surface == 1 && statistic => F::Apcp,
        // ECMWF total precipitation since the run, metres.
        (0, 1, 193) if centre == ECMWF && statistic => return Some((F::Apcp, 1000.0)),
        (0, 2, 22) if surface == 1 || (surface == 103 && at(10.0)) => F::Gust,
        // GEM's precipitation type is an average over the window.
        (0, 1, 192) if centre == CMC => F::Rain,
        (0, 1, 193) if centre == CMC => F::Freezing,
        (0, 1, 194) if centre == CMC => F::Pellets,
        (0, 1, 195) if centre == CMC => F::Snow,
        _ if statistic => return None,
        (0, 0, 0) if surface == 103 && at(2.0) => F::T2,
        (0, 0, 6) if surface == 103 && at(2.0) => F::Td2,
        (0, 1, 1) if surface == 103 && at(2.0) => F::Rh2,
        (0, 2, 2) if surface == 103 && at(10.0) => F::U10,
        (0, 2, 3) if surface == 103 && at(10.0) => F::V10,
        (0, 2, 1) if surface == 103 && at(10.0) => F::Wspd10,
        (0, 2, 0) if surface == 103 && at(10.0) => F::Wdir10,
        // PRMSL; ECMWF's msl is plain pressure at sea level.
        (0, 3, 1 | 0) if surface == 101 => F::Mslp,
        // HRRR / RAP publish MSLP as MSLMA, RRFS as MSLET.
        (0, 3, 198 | 192) if surface == 101 => F::Mslp,
        // Total cloud: GFS at surface 10, RRFS and GEM at 200, NBM at the surface. ECMWF sends
        // a 0-1 fraction under its own number.
        (0, 6, 1) if matches!(surface, 1 | 10 | 200) => F::Cloud,
        (0, 6, 192) if centre == ECMWF => return Some((F::Cloud, 100.0)),
        // Categorical precipitation type (NCEP local numbers and WMO ones).
        (0, 1, 192 | 33) if centre != ECMWF => F::Rain,
        (0, 1, 193 | 34) if centre != ECMWF => F::Freezing,
        (0, 1, 194 | 35) if centre != ECMWF => F::Pellets,
        (0, 1, 195 | 36) if centre != ECMWF => F::Snow,
        (0, 1, 19) if surface == 1 => F::Ptype,
        // Surface CAPE; ECMWF's most-unstable CAPE; GEM's whole-column CAPE.
        (0, 7, 6) if surface == 1 || (centre == ECMWF && surface == 17) || (centre == CMC && surface == 200) => F::Cape,
        // GEM's top soil layer temperature is plain TMP below ground.
        (0, 0, 0) if surface == 106 && at(0.0) => F::SoilT,
        (0, 0, 0) if surface == 100 && at(85000.0) => F::T850,
        (0, 0, 0) if surface == 100 && at(70000.0) => F::T700,
        (0, 0, 0) if surface == 100 && at(50000.0) => F::T500,
        (0, 1, 1) if surface == 100 && at(85000.0) => F::Rh850,
        (0, 2, 2) if surface == 100 && at(85000.0) => F::U850,
        (0, 2, 3) if surface == 100 && at(85000.0) => F::V850,
        (0, 2, 2) if surface == 100 && at(50000.0) => F::U500,
        (0, 2, 3) if surface == 100 && at(50000.0) => F::V500,
        (0, 2, 8) if surface == 100 && at(70000.0) => F::W700,
        (0, 3, 5) if surface == 100 && at(85000.0) => F::Z850,
        (0, 3, 5) if surface == 100 && at(50000.0) => F::Z500,
        (0, 3, 5) if surface == 4 => F::ZFreeze,
        // Land surface: soil temperature and volumetric moisture, 0-10 cm layer.
        (2, 0, 2) if surface == 106 && at(0.0) => F::SoilT,
        (2, 0, 192) if surface == 106 && at(0.0) => F::SoilW,
        _ => return None,
    };
    Some((kind, 1.0))
}

/// Hours from the run to the start of a record's time window (template 8), or its valid hour.
fn record_hour(def: &grib::ProdDefinition) -> Option<i64> {
    use grib::{codetables::grib2::Table4_4 as U, Code};
    let t = def.forecast_time()?;
    let v = i64::from(t.value);
    Some(match t.unit {
        Code::Name(U::Minute) => v / 60,
        Code::Name(U::Hour) => v,
        Code::Name(U::Day) => v * 24,
        Code::Name(U::ThreeHours) => v * 3,
        Code::Name(U::SixHours) => v * 6,
        Code::Name(U::TwelveHours) => v * 12,
        Code::Name(U::Second) => v / 3600,
        _ => return None,
    })
}

/// A Lambert conformal conic grid (GRIB template 3.30), as HRRR and RAP use.
struct LambertSpec {
    projection: grib::projection::Lcc,
    origin: (f64, f64),
    step: (f64, f64),
    ni: usize,
    nj: usize,
    /// Central meridian and cone constant, for turning grid-relative winds to true north.
    lov: f64,
    cone: f64,
}

impl LambertSpec {
    fn new(spec: &grib::def::grib2::template::Template3_30) -> Result<Self> {
        use grib::projection::{Ellipsoid, Lcc, LccParams};
        let deg = |v: f64| v * 1e-6;
        let (a, b) = spec.earth_shape.radii().context("unknown GRIB earth shape")?;
        let (lat1, lat2, lov) = (deg(spec.latin1 as f64), deg(spec.latin2 as f64), deg(spec.lov as f64));
        let projection = Lcc::new(&LccParams { ellipsoid: Ellipsoid::from_a_and_b(a, b), lat_0: deg(spec.lad as f64), lon_0: lov, lat_1: lat1, lat_2: lat2 }).map_err(anyhow::Error::msg)?;
        let origin = projection
            .project(&(deg(spec.first_point_lon as f64).to_radians(), deg(spec.first_point_lat as f64).to_radians()), false)
            .map_err(anyhow::Error::msg)?;
        let step = (
            spec.dx as f64 * if spec.scanning_mode.scans_positively_for_i() { 0.001 } else { -0.001 },
            spec.dy as f64 * if spec.scanning_mode.scans_positively_for_j() { 0.001 } else { -0.001 },
        );
        let (ni, nj) = (spec.ni as usize, spec.nj as usize);
        ensure!(ni > 1 && nj > 1 && ni * nj <= 4_000_000 && step.0 != 0.0 && step.1 != 0.0, "NOAA regional grid has an invalid size");
        Ok(Self { projection, origin, step, ni, nj, lov, cone: cone_constant(lat1, lat2) })
    }
}

/// Lambert cone constant from the two standard parallels (degrees).
fn cone_constant(lat1: f64, lat2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    if (lat1 - lat2).abs() < 1e-6 {
        return p1.sin();
    }
    let t = |p: f64| (std::f64::consts::FRAC_PI_4 + p / 2.0).tan();
    (p1.cos().ln() - p2.cos().ln()) / (t(p2).ln() - t(p1).ln())
}

/// Grid-relative (u, v) at longitude `lon` on a Lambert grid → earth-relative (east, north).
fn earth_wind(u: f32, v: f32, lon: f64, lov: f64, cone: f64) -> (f32, f32) {
    let d = ((lon - lov + 540.0).rem_euclid(360.0) - 180.0).to_radians();
    let alpha = (cone * d) as f32;
    let (s, c) = alpha.sin_cos();
    (c * u + s * v, -s * u + c * v)
}

/// Bilinear weights from a regular lat/lon grid to the grid nodes.
struct Sampler {
    /// Per node: four (cell index, weight) pairs, or None outside the file's area.
    taps: Vec<Option<[(usize, f32); 4]>>,
}

impl Sampler {
    #[cfg(test)]
    fn new(north: f64, west: f64, width: usize, height: usize, points: &[(f64, f64)]) -> Self {
        Self::regular(north, west, RESOLUTION, width, height, points)
    }

    /// Nearest cell on any grid NOAA or ECMWF sends that isn't regular lat/lon or Lambert (RRFS's
    /// rotated lat/lon): cells are bucketed by half degree and each node takes the closest one
    /// within half a degree. `cells` are (lat, lon) by cell index.
    fn nearest(cells: &[(f64, f64)], points: &[(f64, f64)]) -> Self {
        let key = |lat: f64, lon: f64| ((lat * 2.0).floor() as i32, (lon * 2.0).floor() as i32);
        let mut buckets: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (k, &(lat, lon)) in cells.iter().enumerate() {
            buckets.entry(key(lat, lon)).or_default().push(k);
        }
        let taps = points
            .iter()
            .map(|&(lat, lon)| {
                let (by, bx) = key(lat, lon);
                let scale = lat.to_radians().cos();
                let mut best: Option<(usize, f64)> = None;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        for &k in buckets.get(&(by + dy, bx + dx)).into_iter().flatten() {
                            let (clat, clon) = cells[k];
                            let d = (clat - lat).powi(2) + ((clon - lon) * scale).powi(2);
                            if best.is_none_or(|(_, b)| d < b) {
                                best = Some((k, d));
                            }
                        }
                    }
                }
                best.filter(|(_, d)| *d <= 0.25).map(|(k, _)| [(k, 1.0), (k, 0.0), (k, 0.0), (k, 0.0)])
            })
            .collect();
        Self { taps }
    }

    /// Bilinear weights on a regular lat/lon grid of `res` degrees (GFS and ECMWF 0.25°, GEM 0.5°).
    fn regular(north: f64, west: f64, res: f64, width: usize, height: usize, points: &[(f64, f64)]) -> Self {
        let taps = points
            .iter()
            .map(|&(lat, lon)| {
                let x = (lon - west) / res;
                let y = (north - lat) / res;
                if x < 0.0 || y < 0.0 || x > (width - 1) as f64 || y > (height - 1) as f64 {
                    return None;
                }
                let (x0, y0) = (x.floor() as usize, y.floor() as usize);
                let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
                let (dx, dy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
                Some([
                    (y0 * width + x0, (1.0 - dx) * (1.0 - dy)),
                    (y0 * width + x1, dx * (1.0 - dy)),
                    (y1 * width + x0, (1.0 - dx) * dy),
                    (y1 * width + x1, dx * dy),
                ])
            })
            .collect();
        Self { taps }
    }

    /// Bilinear weights on a Lambert conformal grid (HRRR, RAP): each node is projected into the
    /// grid's x / y and sampled between the four surrounding cells (row-major `j * ni + i`).
    fn lambert(spec: &LambertSpec, points: &[(f64, f64)]) -> Self {
        let taps = points
            .iter()
            .map(|&(lat, lon)| {
                let (x, y) = spec.projection.project(&(lon.to_radians(), lat.to_radians()), false).ok()?;
                let x = (x - spec.origin.0) / spec.step.0;
                let y = (y - spec.origin.1) / spec.step.1;
                let (w, h) = (spec.ni, spec.nj);
                if x < 0.0 || y < 0.0 || x > (w - 1) as f64 || y > (h - 1) as f64 {
                    return None;
                }
                let (x0, y0) = (x.floor() as usize, y.floor() as usize);
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                let (dx, dy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
                Some([
                    (y0 * w + x0, (1.0 - dx) * (1.0 - dy)),
                    (y0 * w + x1, dx * (1.0 - dy)),
                    (y1 * w + x0, (1.0 - dx) * dy),
                    (y1 * w + x1, dx * dy),
                ])
            })
            .collect();
        Self { taps }
    }

    fn sample(&self, cells: &[f32]) -> Vec<f32> {
        self.taps
            .iter()
            .map(|taps| {
                // Missing cells (soil over lakes) are skipped and the rest re-weighted, so a
                // shoreline node takes the land value; mostly-missing stays missing.
                let (mut total, mut weight) = (0.0, 0.0);
                for &(k, w) in taps.iter().flatten() {
                    if cells[k].is_finite() {
                        total += cells[k] * w;
                        weight += w;
                    }
                }
                if weight > 0.5 { total / weight } else { f32::NAN }
            })
            .collect()
    }
}

/// Decode one model file (one or more GRIB2 records for one hour) and sample every field the
/// grid uses at the nodes. Regular lat/lon (GFS, GEM, ECMWF), Lambert (HRRR, NBM) and any other
/// grid the GRIB reader can place (RRFS's rotated lat/lon) all work.
fn decode(bytes: &[u8], points: &[(f64, f64)]) -> Result<HashMap<F, Vec<f32>>> {
    let message = grib::from_reader(std::io::Cursor::new(bytes))?;
    let mut out: HashMap<F, Vec<f32>> = HashMap::new();
    // The file's grid (shared by every record): cell index of each value, and the node sampler.
    let mut layout: Option<(Vec<usize>, usize, Sampler)> = None;
    // (central meridian, cone constant) when the file is on a Lambert grid.
    let mut lambert: Option<(f64, f64)> = None;
    // Per node, the angle of the grid's +i axis from east (radians) on a rotated grid whose
    // winds are grid-relative.
    let mut grid_turn: Option<Vec<f32>> = None;
    for (_, field) in message.iter() {
        let discipline = field.indicator().discipline;
        let centre = field.identification().centre_id();
        let def = field.prod_def();
        let (Some(category), Some(number)) = (def.parameter_category(), def.parameter_number()) else { continue };
        let Some((level, _)) = def.fixed_surfaces() else { continue };
        let template = def.prod_tmpl_num();
        let Some((mut kind, scale)) = classify(centre, discipline, category, number, template, level.surface_type, level.value() as f64) else { continue };
        // A precipitation window that doesn't start at the run is a bucket.
        let window_start = if kind == F::Apcp { record_hour(def).unwrap_or(0) } else { 0 };
        if kind == F::Apcp && window_start > 0 {
            kind = F::ApcpBucket;
        }
        // HRRR / RAP / NBM: a Lambert grid; values are laid out row by row from the (i, j) indices.
        if layout.is_none() {
            if let Ok(grib::GridDefinitionTemplateValues::Template30(spec)) = grib::GridDefinitionTemplateValues::try_from(field.grid_def()) {
                let spec = LambertSpec::new(&spec)?;
                let index = field.ij()?.map(|(i, j)| j * spec.ni + i).collect::<Vec<_>>();
                ensure!(index.iter().all(|k| *k < spec.ni * spec.nj), "NOAA regional grid indices are out of range");
                let sampler = Sampler::lambert(&spec, points);
                layout = Some((index, spec.ni * spec.nj, sampler));
                lambert = Some((spec.lov, spec.cone));
            }
        }
        if layout.is_none() {
            let coordinates: Vec<(f64, f64)> = field.latlons()?.map(|(lat, lon)| (lat as f64, (lon as f64 + 180.0).rem_euclid(360.0) - 180.0)).collect();
            ensure!(!coordinates.is_empty() && coordinates.len() <= 1_200_000, "model region is empty or too large");
            let north = coordinates.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
            let south = coordinates.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
            let east = coordinates.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
            let west = coordinates.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
            // The step between the first two points along a row (0.25° GFS / ECMWF, 0.5° GEM).
            let res = coordinates.get(1).map(|b| ((b.1 - coordinates[0].1).abs() * 1000.0).round() / 1000.0).filter(|r| *r > 0.0 && *r <= 1.0).unwrap_or(RESOLUTION);
            let width = ((east - west) / res).round() as usize + 1;
            let height = ((north - south) / res).round() as usize + 1;
            if width * height == coordinates.len() {
                let index = coordinates
                    .iter()
                    .map(|(lat, lon)| ((north - lat) / res).round() as usize * width + ((lon - west) / res).round() as usize)
                    .collect();
                layout = Some((index, width * height, Sampler::regular(north, west, res, width, height, points)));
            } else {
                // Any other grid (RRFS's rotated lat/lon): nearest cell, and the local direction of
                // the grid's rows for turning grid-relative winds.
                let (ni, _) = field.grid_shape()?;
                let sampler = Sampler::nearest(&coordinates, points);
                let turn = sampler
                    .taps
                    .iter()
                    .map(|taps| {
                        let Some([(k, _), ..]) = taps else { return 0.0 };
                        let (a, b) = if (k + 1) % ni != 0 && k + 1 < coordinates.len() { (*k, k + 1) } else { (k - 1, *k) };
                        let (la, lo) = coordinates[a];
                        let (lb, lob) = coordinates[b];
                        let dx = ((lob - lo + 540.0).rem_euclid(360.0) - 180.0) * la.to_radians().cos();
                        (lb - la).atan2(dx) as f32
                    })
                    .collect();
                grid_turn = Some(turn);
                layout = Some(((0..coordinates.len()).collect(), coordinates.len(), sampler));
            }
        }
        let (index, cells_len, sampler) = layout.as_ref().context("no grid")?;
        let decoder = grib::Grib2SubmessageDecoder::from(field)?;
        let mut cells = vec![f32::NAN; *cells_len];
        let mut count = 0;
        for (k, value) in index.iter().zip(decoder.dispatch()?) {
            cells[*k] = value * scale;
            count += 1;
        }
        ensure!(count == *cells_len, "model records use different grids");
        let nodes = sampler.sample(&cells);
        if kind == F::Apcp && out.contains_key(&kind) {
            // APCP run totals can come twice; the larger is the longer total.
            let previous = out.get_mut(&kind).expect("present");
            for (p, v) in previous.iter_mut().zip(nodes) {
                if v.is_finite() && (!p.is_finite() || v > *p) {
                    *p = v;
                }
            }
        } else if kind == F::ApcpBucket {
            // Of two buckets ending at this hour, the longer (earlier start) is kept.
            let longer = out.get(&F::ApcpFrom).is_none_or(|f| (f[0] as i64) > window_start);
            if longer {
                out.insert(F::ApcpFrom, vec![window_start as f32]);
                out.insert(kind, nodes);
            }
        } else {
            out.insert(kind, nodes);
        }
    }
    ensure!(out.contains_key(&F::T2), "model file has no 2 m temperature");
    // Relative humidity from the dew point where only that came (ECMWF).
    if !out.contains_key(&F::Rh2) {
        if let Some(td) = out.get(&F::Td2) {
            let rh = out[&F::T2].iter().zip(td).map(|(t, d)| relative_humidity(*t, *d)).collect();
            out.insert(F::Rh2, rh);
        }
    }
    // Wind from speed and direction (NBM; the direction is where it blows from, true north, so
    // it is never turned below).
    let earth_relative_surface_wind = !out.contains_key(&F::U10) && out.contains_key(&F::Wspd10);
    if earth_relative_surface_wind {
        if let (Some(s), Some(d)) = (out.get(&F::Wspd10), out.get(&F::Wdir10)) {
            let (u, v): (Vec<f32>, Vec<f32>) = s.iter().zip(d).map(|(s, d)| { let r = d.to_radians(); (-s * r.sin(), -s * r.cos()) }).unzip();
            out.insert(F::U10, u);
            out.insert(F::V10, v);
        }
    }
    // ECMWF's precipitation type to the four categorical flags.
    if let Some(codes) = out.remove(&F::Ptype) {
        let flag = |set: &[i32]| codes.iter().map(|c| if c.is_finite() && set.contains(&(c.round() as i32)) { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
        out.entry(F::Rain).or_insert_with(|| flag(&[1, 7, 11]));
        out.entry(F::Freezing).or_insert_with(|| flag(&[3, 12]));
        out.entry(F::Pellets).or_insert_with(|| flag(&[8]));
        out.entry(F::Snow).or_insert_with(|| flag(&[5, 6, 7]));
    }
    // Grid-relative winds point along the grid's axes: turn them to true north and east.
    let turn_winds = |out: &mut HashMap<F, Vec<f32>>, uf: F, vf: F| {
        let (Some(u), Some(v)) = (out.get(&uf).cloned(), out.get(&vf).cloned()) else { return };
        let (mut east, mut north) = (Vec::with_capacity(u.len()), Vec::with_capacity(v.len()));
        for (p, ((uu, vv), (_, lon))) in u.iter().zip(&v).zip(points).enumerate() {
            let (e, n) = if let Some((lov, cone)) = lambert {
                earth_wind(*uu, *vv, *lon, lov, cone)
            } else if let Some(turn) = &grid_turn {
                let (s, c) = turn[p].sin_cos();
                (c * uu - s * vv, s * uu + c * vv)
            } else {
                (*uu, *vv)
            };
            east.push(e);
            north.push(n);
        }
        out.insert(uf, east);
        out.insert(vf, north);
    };
    if lambert.is_some() || grid_turn.is_some() {
        for (u, v) in [(F::U10, F::V10), (F::U850, F::V850), (F::U500, F::V500)] {
            if !(earth_relative_surface_wind && u == F::U10) {
                turn_winds(&mut out, u, v);
            }
        }
    }
    Ok(out)
}

/// The first record of a GRIB2 file sampled at `points` (lat, lon), with the run's reference time
/// (Unix seconds). Used by the "chance of" graphics (WPC winter probabilities, NBM rain
/// probabilities) on Lambert or lat/lon grids.
pub fn sample_first_record(bytes: &[u8], points: &[(f64, f64)]) -> Result<(Vec<f32>, i64)> {
    let (mut records, run) = sample_records(bytes, points, 1)?;
    Ok((records.swap_remove(0), run))
}

/// Up to `max` records of a GRIB2 file sampled at `points` (all records share one grid), with the
/// run's reference time. Used by the GEFS ensemble chance maps (CWXB-58), whose byte range holds
/// precipitation and its rain / snow / ice shares together.
pub fn sample_records(bytes: &[u8], points: &[(f64, f64)], max: usize) -> Result<(Vec<Vec<f32>>, i64)> {
    let message = grib::from_reader(std::io::Cursor::new(bytes))?;
    let mut out = Vec::new();
    let mut run = 0;
    let mut sampler: Option<(Vec<usize>, usize, Sampler)> = None;
    for (_, field) in message.iter().take(max) {
        let (records, r) = sample_field(field, points, &mut sampler)?;
        out.push(records);
        run = r;
    }
    ensure!(!out.is_empty(), "GRIB file has no records");
    Ok((out, run))
}

fn sample_field<R: grib::Grib2Read>(field: grib::SubMessage<'_, R>, points: &[(f64, f64)], sampler_cache: &mut Option<(Vec<usize>, usize, Sampler)>) -> Result<(Vec<f32>, i64)> {
    let t = field.identification().ref_time_unchecked();
    let run = chrono::NaiveDate::from_ymd_opt(t.year as i32, t.month as u32, t.day as u32)
        .and_then(|d| d.and_hms_opt(t.hour as u32, t.minute as u32, t.second as u32))
        .context("GRIB reference time is invalid")?
        .and_utc()
        .timestamp();
    if sampler_cache.is_none() {
        *sampler_cache = Some(if let Ok(grib::GridDefinitionTemplateValues::Template30(spec)) = grib::GridDefinitionTemplateValues::try_from(field.grid_def()) {
            let spec = LambertSpec::new(&spec)?;
            let index = field.ij()?.map(|(i, j)| j * spec.ni + i).collect::<Vec<_>>();
            ensure!(index.iter().all(|k| *k < spec.ni * spec.nj), "NOAA grid indices are out of range");
            (index, spec.ni * spec.nj, Sampler::lambert(&spec, points))
        } else {
            let coordinates: Vec<(f64, f64)> = field.latlons()?.map(|(lat, lon)| (lat as f64, (lon as f64 + 180.0).rem_euclid(360.0) - 180.0)).collect();
            ensure!(!coordinates.is_empty() && coordinates.len() <= 4_000_000, "grid is empty or too large");
            (((0..coordinates.len()).collect()), coordinates.len(), Sampler::nearest(&coordinates, points))
        });
    }
    let (index, cells_len, sampler) = sampler_cache.as_ref().context("sampler")?;
    let decoder = grib::Grib2SubmessageDecoder::from(field)?;
    let mut cells = vec![f32::NAN; *cells_len];
    for (k, value) in index.iter().zip(decoder.dispatch()?) {
        cells[*k] = value;
    }
    Ok((sampler.sample(&cells), run))
}

/// Relative humidity (%) from temperature and dew point (K), Magnus formula.
fn relative_humidity(t: f32, td: f32) -> f32 {
    let e = |c: f32| (17.625 * c / (c + 243.04)).exp();
    (100.0 * e(td - 273.15) / e(t - 273.15)).clamp(0.0, 100.0)
}

/// The last lead for `hours` from `first`: within the run, and on an hour the model publishes.
fn last_lead(model: GridModel, first: i64, hours: u32) -> i64 {
    let last = (first + i64::from(hours)).min(max_lead(model));
    last / step_at(model, last) * step_at(model, last)
}

/// Where a model's files come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feed {
    /// The relay's NOMADS filter, cropped to the view (source name).
    Relay(&'static str),
    /// NOAA's copy of Environment Canada's GEM control run, through NOMADS' own filter (cropped).
    Gem,
    /// NOAA RRFS 13 km North America files on NOMADS: only the map's fields, by byte range.
    Rrfs,
    /// ECMWF open data (its Amazon mirror): only the map's fields, by byte range.
    Ecmwf,
    /// NOAA RAP 13 km CONUS files on NOMADS, hourly runs: only the map's fields, by byte range.
    /// Not through the relay: its runs are 6-hourly and at least 6 hours old, which would leave
    /// little of a 21-hour RAP run (CWXB-58).
    Rap,
    /// NOAA RRFS 3 km CONUS files on NOMADS: only the map's fields, by byte range.
    Rrfs3,
}

fn feed(model: GridModel) -> Option<Feed> {
    Some(match model {
        GridModel::Gfs => Feed::Relay("gfs"),
        GridModel::Hrrr => Feed::Relay("hrrr"),
        GridModel::Nbm => Feed::Relay("nbm"),
        // DWD ICON: the relay crops DWD's global files (they're too big to read in the app).
        GridModel::Icon => Feed::Relay("icon"),
        GridModel::Nam => Feed::Rrfs,
        GridModel::Gem => Feed::Gem,
        GridModel::Rap => Feed::Rap,
        GridModel::Rrfs3 => Feed::Rrfs3,
        GridModel::Ecmwf => Feed::Ecmwf,
        GridModel::Blend => return None,
    })
}

/// Whether the model's files carry the upper-air fields (850 / 700 / 500 mb, freezing level) the
/// winter and severe layers need. The others show NOAA GFS for those layers.
pub fn has_upper_air(model: GridModel) -> bool {
    matches!(model, GridModel::Gfs | GridModel::Gem)
}

/// Hours between published files at `lead`.
fn step_at(model: GridModel, lead: i64) -> i64 {
    match model {
        GridModel::Gfs => if lead <= 120 { 1 } else { 3 },
        GridModel::Hrrr | GridModel::Nam | GridModel::Rap | GridModel::Rrfs3 => 1,
        GridModel::Nbm => if lead <= 48 { 1 } else if lead <= 192 { 3 } else { 6 },
        GridModel::Gem => if lead <= 192 { 3 } else { 6 },
        GridModel::Ecmwf => if lead <= 144 { 3 } else { 6 },
        GridModel::Icon => if lead <= 78 { 1 } else { 3 },
        GridModel::Blend => 1,
    }
}

/// Hours read file by file from the start before the schedule thins out. Models read whole
/// North America files (RRFS) keep it short.
fn hourly_window(model: GridModel) -> i64 {
    match model {
        GridModel::Nam | GridModel::Rrfs3 => 6,
        GridModel::Icon => 12,
        _ => HOURLY_LEADS,
    }
}

/// Hours between runs the grid uses (models that only reach 7 days at 00 and 12 UTC use those).
fn cycle_hours(model: GridModel) -> i64 {
    match model {
        GridModel::Gem | GridModel::Ecmwf | GridModel::Icon => 12,
        // A new RAP run every hour.
        GridModel::Rap => 1,
        _ => 6,
    }
}

/// Hours after a run's start before its files are usually all out.
fn publish_delay(model: GridModel) -> i64 {
    match model {
        GridModel::Nam | GridModel::Rap | GridModel::Rrfs3 => 2,
        GridModel::Gem => 6,
        GridModel::Ecmwf => 8,
        _ => 4,
    }
}

/// The newest run whose last needed file is out, for models not read through the relay.
async fn latest_run(model: GridModel, feed: Feed, hours: u32, timeout: std::time::Duration) -> Result<i64> {
    let cycle = cycle_hours(model) * 3600;
    let now = chrono::Utc::now().timestamp();
    let mut run = (now - publish_delay(model) * 3600).div_euclid(cycle) * cycle;
    let mut last_error = None;
    for _ in 0..4 {
        let first = ((now - run).div_euclid(3600) - 1).max(1);
        let last = last_lead(model, first, hours);
        match crate::net::http().get(index_url(feed, run, last)).timeout(timeout).send().await {
            Ok(r) if r.status().is_success() => return Ok(run),
            Ok(r) => last_error = Some(anyhow!("{} for the {} run", r.status(), run_label(run))),
            Err(e) => last_error = Some(e.into()),
        }
        run -= cycle;
    }
    Err(last_error.unwrap_or_else(|| anyhow!("no run")).context(format!("No recent {} run is out yet", model.credit())))
}

/// Newest RAP / RRFS 3 km run with `hours` of loop out (future radar loops).
pub async fn loop_run(model: GridModel, hours: u32) -> Result<i64> {
    let feed = feed(model).filter(|f| matches!(f, Feed::Rap | Feed::Rrfs3)).ok_or_else(|| anyhow!("{} loops aren't read from NOMADS", model.credit()))?;
    latest_run(model, feed, hours, std::time::Duration::from_secs(20)).await
}

/// One hour's composite reflectivity (REFC) record of a RAP / RRFS 3 km file, by byte range from
/// its .idx (whole CONUS; the loop crops it to its region after decoding).
pub async fn reflectivity_file(model: GridModel, run: i64, lead: i64, timeout: std::time::Duration) -> Result<bytes::Bytes> {
    let (date, hh) = run_parts(run);
    let file = match model {
        GridModel::Rap => rap_url(&date, &hh, lead),
        GridModel::Rrfs3 => rrfs3_url(&date, &hh, lead),
        _ => anyhow::bail!("{} loops aren't read from NOMADS", model.credit()),
    };
    let index = crate::net::check(crate::net::http().get(format!("{file}.idx")).timeout(timeout).send().await?).await?.text().await?;
    let lines: Vec<(u64, &str)> = index.lines().filter_map(|l| Some((l.split(':').nth(1)?.parse().ok()?, l))).collect();
    let (k, (start, _)) = lines
        .iter()
        .enumerate()
        .find(|(_, (_, l))| l.contains(":REFC:entire atmosphere") && !l.contains(" ave ") && !l.contains(" max "))
        .with_context(|| format!("{} file has no composite reflectivity", model.credit()))?;
    let range = lines.get(k + 1).map_or(format!("bytes={start}-"), |(next, _)| format!("bytes={start}-{}", next - 1));
    let response = crate::net::check(crate::net::http().get(&file).header("Range", range).timeout(timeout).send().await?).await?;
    Ok(response.bytes().await?)
}

fn run_label(run: i64) -> String {
    chrono::DateTime::from_timestamp(run, 0).map(|t| t.format("%Y-%m-%d %HZ").to_string()).unwrap_or_default()
}

/// The newest 00/06/12/18 UTC run with every file out: one full cycle back, the same rule the
/// relay's model-run route uses. Worked out here, so a slow or unreachable relay no longer
/// stops model maps.
pub fn cycle_run(now: i64) -> i64 {
    const CYCLE: i64 = 6 * 3600;
    (now - CYCLE).div_euclid(CYCLE) * CYCLE
}

/// NOAA's own NOMADS filter link for a model file cropped to a region: the same link the relay's
/// model-frame route builds, so the app reads NOAA directly and uses the relay only as a backup.
/// `fields`: "grid" (map grid), "standard" (futurecast) or "" (reflectivity / precipitation
/// only). None for sources NOMADS doesn't filter.
pub fn nomads_filter_url(source: &str, fields: &str, run: i64, lead: i64, south: f64, west: f64, north: f64, east: f64) -> Option<String> {
    let (date, hh) = run_parts(run);
    // Whole 5° like the relay, so neighbouring views share files.
    let s = ((south / 5.0).floor() * 5.0) as i32;
    let w = ((west / 5.0).floor() * 5.0) as i32;
    let n = ((north / 5.0).ceil() * 5.0) as i32;
    let e = ((east / 5.0).ceil() * 5.0) as i32;
    let grid = fields == "grid";
    const RAPID_GRID: &str = "lev_2_m_above_ground=on&lev_10_m_above_ground=on&lev_surface=on&lev_mean_sea_level=on&lev_entire_atmosphere=on&var_TMP=on&var_DPT=on&var_RH=on&var_UGRD=on&var_VGRD=on&var_GUST=on&var_MSLMA=on&var_TCDC=on&var_APCP=on&var_CAPE=on&var_CRAIN=on&var_CSNOW=on&var_CFRZR=on&var_CICEP=on";
    const REFC: &str = "lev_entire_atmosphere=on&var_REFC=on";
    let (script, dir, file, vars) = match source {
        "hrrr" => ("hrrr_2d", format!("/hrrr.{date}/conus"), format!("hrrr.t{hh}z.wrfsfcf{lead:02}.grib2"), if grid { RAPID_GRID.to_string() } else { REFC.to_string() }),
        "rap" => ("rap", format!("/rap.{date}"), format!("rap.t{hh}z.awp130pgrbf{lead:02}.grib2"), if grid { RAPID_GRID.to_string() } else { REFC.to_string() }),
        "nbm" => ("blend", format!("/blend.{date}/{hh}/core"), format!("blend.t{hh}z.core.f{lead:03}.co.grib2"), {
            let mut v = "lev_surface=on&var_ASNOW=on&var_FICEAC=on".to_string();
            if grid {
                v.push_str("&lev_2_m_above_ground=on&lev_10_m_above_ground=on&var_TMP=on&var_DPT=on&var_RH=on&var_WIND=on&var_WDIR=on&var_GUST=on&var_TCDC=on&var_APCP=on&var_CAPE=on&var_PTYPE=on&var_TSTM=on");
            }
            v
        }),
        "gfs" => ("gfs_0p25", format!("/gfs.{date}/{hh}/atmos"), format!("gfs.t{hh}z.pgrb2.0p25.f{lead:03}"), {
            let mut v = "lev_surface=on&var_PRATE=on&var_CRAIN=on&var_CSNOW=on&var_CICEP=on&var_CFRZR=on".to_string();
            match fields {
                "standard" => v.push_str("&lev_2_m_above_ground=on&var_TMP=on&var_DPT=on&var_RH=on&lev_entire_atmosphere=on&var_REFC=on&var_APCP=on&lev_10_m_above_ground=on&var_UGRD=on&var_VGRD=on&var_GUST=on&lev_mean_sea_level=on&var_PRMSL=on"),
                "grid" => v.push_str("&lev_2_m_above_ground=on&lev_10_m_above_ground=on&lev_mean_sea_level=on&lev_entire_atmosphere=on&lev_850_mb=on&lev_700_mb=on&lev_500_mb=on&lev_0C_isotherm=on&lev_0-0.1_m_below_ground=on&var_TMP=on&var_RH=on&var_UGRD=on&var_VGRD=on&var_GUST=on&var_PRMSL=on&var_TCDC=on&var_APCP=on&var_CAPE=on&var_VVEL=on&var_HGT=on&var_TSOIL=on&var_SOILW=on"),
                _ => {}
            }
            v
        }),
        _ => return None,
    };
    let dir = dir.replace('/', "%2F");
    Some(format!("https://nomads.ncep.noaa.gov/cgi-bin/filter_{script}.pl?subregion=&leftlon={w}&rightlon={e}&toplat={n}&bottomlat={s}&dir={dir}&file={file}&{vars}"))
}

/// A cropped model file straight from NOMADS, falling back to the relay's model-frame route
/// (`relay_path`) when NOMADS fails or the source isn't one NOMADS filters.
pub async fn nomads_or_relay(direct: Option<String>, relay_path: &str, timeout: std::time::Duration) -> Result<bytes::Bytes> {
    if let Some(url) = direct {
        let attempt = async {
            let response = crate::net::http().get(&url).timeout(timeout).send().await?;
            let bytes = crate::net::check(response).await?.bytes().await?;
            // NOMADS answers a missing file with a short HTML page, not GRIB.
            ensure!(bytes.starts_with(b"GRIB"), "NOMADS sent no GRIB data");
            anyhow::Ok(bytes)
        };
        match attempt.await {
            Ok(bytes) => return Ok(bytes),
            Err(e) => log::warn!("NOMADS direct read failed ({e:#}); trying the relay"),
        }
    }
    Ok(crate::net::broadcaster_route(relay_path, timeout).await?.bytes().await?)
}

/// (YYYYMMDD, HH) of a run.
fn run_parts(run: i64) -> (String, String) {
    let t = chrono::DateTime::from_timestamp(run, 0).unwrap_or_default();
    (t.format("%Y%m%d").to_string(), t.format("%H").to_string())
}

/// The file's inventory (RRFS .idx, ECMWF .index, GEM .idx).
fn index_url(feed: Feed, run: i64, lead: i64) -> String {
    let (date, hh) = run_parts(run);
    match feed {
        Feed::Rrfs => format!("{}.idx", rrfs_url(&date, &hh, lead)),
        Feed::Rap => format!("{}.idx", rap_url(&date, &hh, lead)),
        Feed::Rrfs3 => format!("{}.idx", rrfs3_url(&date, &hh, lead)),
        Feed::Ecmwf => format!("{}.index", ecmwf_base(ECMWF_MIRRORS[0].0, &date, &hh, lead)),
        Feed::Gem => format!("https://nomads.ncep.noaa.gov/pub/data/nccf/com/naefs/prod/cmce.{date}/{hh}/pgrb2ap5/cmc_gec00.t{hh}z.pgrb2a.0p50.f{lead:03}.idx"),
        Feed::Relay(_) => String::new(),
    }
}

fn rap_url(date: &str, hh: &str, lead: i64) -> String {
    format!("https://nomads.ncep.noaa.gov/pub/data/nccf/com/rap/prod/rap.{date}/rap.t{hh}z.awp130pgrbf{lead:02}.grib2")
}

fn rrfs3_url(date: &str, hh: &str, lead: i64) -> String {
    format!("https://nomads.ncep.noaa.gov/pub/data/nccf/com/rrfs/prod/rrfs.{date}/{hh}/rrfs.t{hh}z.2dfld.3km.f{lead:03}.conus.grib2")
}

fn rrfs_url(date: &str, hh: &str, lead: i64) -> String {
    format!("https://nomads.ncep.noaa.gov/pub/data/nccf/com/rrfs/prod/rrfs.{date}/{hh}/rrfs.t{hh}z.2dfld.13km.f{lead:03}.na.grib2")
}

/// ECMWF's open-data copies, tried in order: (root, serves several ranges in one request).
/// ECMWF's own server answers a multi-range request with one multipart file; the cloud mirrors
/// take one range per request, and Amazon's bucket answers "SlowDown" (503) on busy mornings.
const ECMWF_MIRRORS: &[(&str, bool)] = &[
    ("https://data.ecmwf.int/forecasts", true),
    ("https://storage.googleapis.com/ecmwf-open-data", false),
    ("https://ecmwf-forecasts.s3.eu-central-1.amazonaws.com", false),
];

fn ecmwf_base(root: &str, date: &str, hh: &str, lead: i64) -> String {
    format!("{root}/{date}/{hh}z/ifs/0p25/oper/{date}{hh}0000-{lead}h-oper-fc")
}

/// Byte ranges of the map's surface fields in an ECMWF `.index` (one JSON object per line).
fn ecmwf_ranges(index: &str) -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = index
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|j| j["levtype"] == "sfc" && ECMWF_FIELDS.contains(&j["param"].as_str().unwrap_or_default()))
        .filter_map(|j| Some((j["_offset"].as_u64()?, j["_length"].as_u64()?)))
        .filter(|(_, l)| *l > 0)
        .map(|(o, l)| (o, o + l - 1))
        .collect();
    ranges.sort_unstable();
    ranges
}

/// Join ranges closer than `gap` bytes, so a one-range-per-request mirror gets a few requests per
/// file instead of one per field. Returns the spans to download.
fn coalesce(ranges: &[(u64, u64)], gap: u64) -> Vec<(u64, u64)> {
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for &(a, b) in ranges {
        match merged.last_mut() {
            Some(last) if a <= last.1.saturating_add(1 + gap) => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// Cut the wanted records out of downloaded spans (each span starts at its own offset).
fn cut_records(spans: &[((u64, u64), bytes::Bytes)], wanted: &[(u64, u64)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for &(a, b) in wanted {
        let ((s, _), data) = spans.iter().find(|((s, e), _)| *s <= a && b <= *e).context("ECMWF record outside the downloaded spans")?;
        let (from, to) = ((a - s) as usize, (b - s) as usize + 1);
        ensure!(to <= data.len(), "ECMWF mirror sent a short range ({} of {} bytes)", data.len(), to);
        out.extend_from_slice(&data[from..to]);
    }
    Ok(out)
}

/// One ECMWF file's map fields from one mirror.
async fn ecmwf_from(root: &str, multi_range: bool, date: &str, hh: &str, lead: i64, timeout: std::time::Duration) -> Result<Vec<u8>> {
    let base = ecmwf_base(root, date, hh, lead);
    let index = crate::net::check(crate::net::http().get(format!("{base}.index")).timeout(timeout).send().await?).await?.text().await?;
    let ranges = ecmwf_ranges(&index);
    ensure!(!ranges.is_empty(), "ECMWF inventory has none of the map's fields");
    let file = format!("{base}.grib2");
    if multi_range {
        let spec = coalesce(&ranges, 0).iter().map(|(a, b)| format!("{a}-{b}")).collect::<Vec<_>>().join(",");
        let response = crate::net::check(crate::net::http().get(&file).header("Range", format!("bytes={spec}")).timeout(timeout * 2).send().await?).await?;
        let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let body = response.bytes().await?;
        return if content_type.starts_with("multipart/byteranges") {
            multipart_body(&content_type, &body).context("ECMWF answered an unreadable multi-part file")
        } else {
            // One joined span comes back as a plain 206.
            Ok(body.to_vec())
        };
    }
    // About 1 MB of unwanted bytes saves a request or two per file.
    let spans = coalesce(&ranges, 1 << 20);
    let parts: Vec<Result<((u64, u64), bytes::Bytes)>> = stream::iter(spans)
        .map(|(a, b)| {
            let file = file.clone();
            async move {
                let response = crate::net::http().get(&file).header("Range", format!("bytes={a}-{b}")).timeout(timeout).send().await?;
                Ok(((a, b), crate::net::check(response).await?.bytes().await?))
            }
        })
        .buffered(2)
        .collect()
        .await;
    let spans = parts.into_iter().collect::<Result<Vec<_>>>()?;
    cut_records(&spans, &ranges)
}

/// RRFS inventory lines the grid uses ("VAR:level:"), instantaneous unless noted.
const RRFS_FIELDS: &[&str] = &[
    ":TMP:2 m above ground:", ":RH:2 m above ground:", ":UGRD:10 m above ground:", ":VGRD:10 m above ground:",
    ":GUST:surface:", ":MSLET:mean sea level:", ":TCDC:entire atmosphere (considered as a single layer):",
    ":APCP:surface:0-", ":CRAIN:surface:", ":CSNOW:surface:", ":CICEP:surface:", ":CFRZR:surface:", ":CAPE:surface:",
    ":HGT:0C isotherm:", ":TSOIL:0-0 m below ground:", ":SOILW:0-0 m below ground:",
];

/// The same fields in NOAA RAP files (mean sea level pressure is MSLMA there).
const RAP_FIELDS: &[&str] = &[
    ":TMP:2 m above ground:", ":RH:2 m above ground:", ":UGRD:10 m above ground:", ":VGRD:10 m above ground:",
    ":GUST:surface:", ":MSLMA:mean sea level:", ":TCDC:entire atmosphere",
    ":APCP:surface:0-", ":CRAIN:surface:", ":CSNOW:surface:", ":CICEP:surface:", ":CFRZR:surface:", ":CAPE:surface:",
    ":HGT:0C isotherm:",
];

/// ECMWF open-data surface parameters the grid uses.
const ECMWF_FIELDS: &[&str] = &["2t", "2d", "10u", "10v", "10fg", "msl", "tcc", "tp", "ptype", "mucape"];

/// One hour's file for a model, from disk when this run's file was downloaded before (CWXB-109).
async fn fetch_file(feed: Feed, run: i64, lead: i64, bounds: (f64, f64, f64, f64), timeout: std::time::Duration) -> Result<bytes::Bytes> {
    let (north, south, west, east) = bounds;
    let snap = |v: f64, up: bool| if up { (v / 5.0).ceil() as i32 * 5 } else { (v / 5.0).floor() as i32 * 5 };
    let (kind, area) = match feed {
        // The relay snaps a region outward to whole 5°, so nearby views share their files.
        Feed::Relay(source) => (format!("grid-{source}"), (snap(south, false), snap(west, false), snap(north, true), snap(east, true))),
        Feed::Gem => ("grid-gem".to_string(), (south.floor() as i32, west.floor() as i32, north.ceil() as i32, east.ceil() as i32)),
        // Whole files: the same for every view.
        Feed::Rrfs => ("grid-rrfs".to_string(), (0, 0, 0, 0)),
        Feed::Rap => ("grid-rap".to_string(), (0, 0, 0, 0)),
        Feed::Rrfs3 => ("grid-rrfs3".to_string(), (0, 0, 0, 0)),
        Feed::Ecmwf => ("grid-ecmwf".to_string(), (0, 0, 0, 0)),
    };
    if let Some(bytes) = crate::model_cache::get(&kind, area, run, lead) {
        return Ok(bytes.into());
    }
    let bytes = download_file(feed, run, lead, bounds, timeout).await?;
    crate::model_cache::put(&kind, area, run, lead, &bytes);
    Ok(bytes)
}

/// The same from the model's maker: the map's fields over the view (cropped where the source can).
async fn download_file(feed: Feed, run: i64, lead: i64, (north, south, west, east): (f64, f64, f64, f64), timeout: std::time::Duration) -> Result<bytes::Bytes> {
    let (date, hh) = run_parts(run);
    match feed {
        Feed::Relay(source) => {
            // The relay snaps the region outward to whole 5° and asks NOMADS for just these fields.
            let region = format!("south={}&west={}&north={}&east={}", south.floor(), west.floor(), north.ceil(), east.ceil());
            let path = format!("model-frame?source={source}&fields=grid&run={run}&lead={lead}&{region}");
            // NOAA directly first; the relay is the backup.
            nomads_or_relay(nomads_filter_url(source, "grid", run, lead, south, west, north, east), &path, timeout).await
        }
        Feed::Gem => {
            // GEM at 0.5° cropped by NOMADS is small: every field on every level, cut to the view.
            let url = format!(
                "https://nomads.ncep.noaa.gov/cgi-bin/filter_cmcens.pl?dir=%2Fcmce.{date}%2F{hh}%2Fpgrb2ap5&file=cmc_gec00.t{hh}z.pgrb2a.0p50.f{lead:03}&all_var=on&all_lev=on&subregion=&leftlon={}&rightlon={}&toplat={}&bottomlat={}",
                west.floor(), east.ceil(), north.ceil(), south.floor()
            );
            let response = crate::net::http().get(&url).timeout(timeout).send().await?;
            Ok(crate::net::check(response).await?.bytes().await?)
        }
        Feed::Rrfs | Feed::Rap | Feed::Rrfs3 => {
            let (file, fields, name) = match feed {
                Feed::Rap => (rap_url(&date, &hh, lead), RAP_FIELDS, "RAP"),
                Feed::Rrfs3 => (rrfs3_url(&date, &hh, lead), RRFS_FIELDS, "RRFS 3 km"),
                _ => (rrfs_url(&date, &hh, lead), RRFS_FIELDS, "RRFS"),
            };
            let index = crate::net::check(crate::net::http().get(format!("{file}.idx")).timeout(timeout).send().await?).await?.text().await?;
            let lines: Vec<(u64, &str)> = index.lines().filter_map(|l| Some((l.split(':').nth(1)?.parse().ok()?, l))).collect();
            let mut ranges = Vec::new();
            for (k, (start, line)) in lines.iter().enumerate() {
                let wanted = fields.iter().any(|f| line.contains(f));
                // Instantaneous records only, except the run-total precipitation.
                let instant = line.contains(":APCP:") || line.trim_end_matches(':').ends_with("hour fcst") || line.trim_end_matches(':').ends_with("anl");
                if wanted && instant {
                    let end = lines.get(k + 1).map(|(s, _)| s - 1);
                    ranges.push((*start, end));
                }
            }
            ensure!(!ranges.is_empty(), "{name} inventory has none of the map's fields");
            let spec = ranges.iter().map(|(a, b)| b.map_or(format!("{a}-"), |b| format!("{a}-{b}"))).collect::<Vec<_>>().join(",");
            let response = crate::net::check(crate::net::http().get(&file).header("Range", format!("bytes={spec}")).timeout(timeout * 2).send().await?).await?;
            let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
            let body = response.bytes().await?;
            if content_type.starts_with("multipart/byteranges") {
                Ok(multipart_body(&content_type, &body).with_context(|| format!("{name} answered an unreadable multi-part file"))?.into())
            } else {
                Ok(body)
            }
        }
        Feed::Ecmwf => {
            // A busy or refusing mirror hands the file to the next one.
            let mut last_error = None;
            for (root, multi_range) in ECMWF_MIRRORS {
                match ecmwf_from(root, *multi_range, &date, &hh, lead, timeout).await {
                    Ok(bytes) => return Ok(bytes.into()),
                    Err(e) => {
                        log::debug!("ECMWF +{lead} h from {root}: {e:#}");
                        last_error = Some(e);
                    }
                }
            }
            Err(last_error.unwrap_or_else(|| anyhow!("no ECMWF mirror")))
        }
    }
}

/// The data parts of a multipart/byteranges answer, joined (each part is whole GRIB records).
fn multipart_body(content_type: &str, body: &[u8]) -> Option<Vec<u8>> {
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let boundary = content_type.split("boundary=").nth(1)?.trim().trim_matches('"');
    let marker = format!("--{boundary}");
    let marker = marker.as_bytes();
    let mut out = Vec::new();
    let mut rest = &body[find(body, marker)? + marker.len()..];
    while !rest.starts_with(b"--") {
        let start = find(rest, b"\r\n\r\n")? + 4;
        let len = find(&rest[start..], marker)?;
        let mut data = &rest[start..start + len];
        if data.ends_with(b"\r\n") {
            data = &data[..data.len() - 2];
        }
        out.extend_from_slice(data);
        rest = &rest[start + len + marker.len()..];
    }
    Some(out)
}

/// Turn precipitation buckets (windows that don't start at the run) into run totals, so every
/// model's frames look like GFS's. A bucket whose start hour wasn't downloaded is spread over the
/// gap since the last total.
fn accumulate(frames: &mut [(i64, HashMap<F, Vec<f32>>)]) {
    let mut totals: Vec<(i64, Vec<f32>)> = Vec::new();
    for (lead, frame) in frames.iter_mut() {
        let from = frame.remove(&F::ApcpFrom).and_then(|v| v.first().copied()).unwrap_or(0.0) as i64;
        let bucket = frame.remove(&F::ApcpBucket);
        if let Some(total) = frame.get(&F::Apcp) {
            totals.push((*lead, total.clone()));
            continue;
        }
        let Some(bucket) = bucket else { continue };
        let total: Vec<f32> = match totals.iter().rev().find(|(l, _)| *l <= from) {
            Some((l, base)) if *l == from => base.iter().zip(&bucket).map(|(a, b)| a + b.max(0.0)).collect(),
            Some((l, base)) => {
                let share = (*lead - l) as f32 / (*lead - from).max(1) as f32;
                base.iter().zip(&bucket).map(|(a, b)| a + b.max(0.0) * share).collect()
            }
            None => bucket.iter().map(|b| b.max(0.0)).collect(),
        };
        frame.insert(F::Apcp, total.clone());
        totals.push((*lead, total));
    }
}

/// False after HRRR from NOAA failed (relay not updated yet) and HRRR fell back to Open-Meteo;
/// true again once a NOAA HRRR grid loads. Keeps the on-air credit honest.
static HRRR_FROM_NOAA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_hrrr_from_noaa(ok: bool) {
    HRRR_FROM_NOAA.store(ok, std::sync::atomic::Ordering::Relaxed);
    if !ok {
        HRRR_FAILED_AT.store(chrono::Utc::now().timestamp(), std::sync::atomic::Ordering::Relaxed);
    }
}

static HRRR_FAILED_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// False for 30 minutes after a NOAA HRRR file was missing; the map shows GFS meanwhile.
pub fn hrrr_available() -> bool {
    HRRR_FROM_NOAA.load(std::sync::atomic::Ordering::Relaxed)
        || chrono::Utc::now().timestamp() - HRRR_FAILED_AT.load(std::sync::atomic::Ordering::Relaxed) > 30 * 60
}

/// Whether a grid of this model over these bounds really comes from NOAA (for credits).
pub fn from_noaa(model: GridModel, bounds: (f64, f64, f64, f64)) -> bool {
    let _ = bounds;
    model.is_noaa()
}

fn max_lead(model: GridModel) -> i64 {
    match model {
        GridModel::Hrrr => 48,
        GridModel::Rap => 21,
        GridModel::Rrfs3 => 48,
        GridModel::Nam => 84,
        GridModel::Nbm => 264,
        GridModel::Ecmwf | GridModel::Gem => 240,
        GridModel::Icon => 180,
        _ => MAX_LEAD,
    }
}

/// Whether a model covers a region: the global ones anywhere; HRRR and NBM inside the
/// continental U.S. within the relay's caps (20° x 30° and 15° x 20°, after it snaps out to
/// whole 5°); RRFS over North America.
pub fn fits(model: GridModel, (north, south, west, east): (f64, f64, f64, f64)) -> bool {
    let (s, w) = ((south / 5.0).floor() * 5.0, (west / 5.0).floor() * 5.0);
    let (n, e) = ((north / 5.0).ceil() * 5.0, (east / 5.0).ceil() * 5.0);
    let conus = s >= 15.0 && n <= 60.0 && w >= -135.0 && e <= -55.0;
    match model {
        GridModel::Gfs | GridModel::Gem | GridModel::Ecmwf | GridModel::Icon | GridModel::Blend => true,
        GridModel::Hrrr => conus && n - s <= 20.0 && e - w <= 30.0,
        GridModel::Nbm => conus && n - s <= 15.0 && e - w <= 20.0,
        // RAP's 13 km CONUS grid (awp130).
        GridModel::Rap => conus,
        // RRFS 3 km CONUS: state- and region-size views, like HRRR (the files are large).
        GridModel::Rrfs3 => conus && n - s <= 20.0 && e - w <= 30.0,
        GridModel::Nam => south >= 10.0 && north <= 75.0 && west >= -170.0 && east <= -50.0,
    }
}

/// Lead hours to download for the hours `first..=last` (absolute hours from the run start):
/// every published hour for the first stretch, then every 3 h, then every 6 h past 120 h, each
/// moved onto an hour the model publishes.
fn leads(model: GridModel, first: i64, last: i64) -> Vec<i64> {
    let on_step = |l: i64| {
        let s = step_at(model, l).max(1);
        (l + s - 1) / s * s
    };
    let hourly_end = first + hourly_window(model);
    let mut out = Vec::new();
    let start = (first - 1).max(if step_at(model, 1) > 1 { 0 } else { 1 });
    let mut lead = start / step_at(model, start) * step_at(model, start);
    while lead < last {
        out.push(lead);
        let gap = if lead < hourly_end { 1 } else if lead < 120 { 3 } else { 6 };
        lead = on_step(lead + gap.max(step_at(model, lead)));
    }
    out.push(last);
    out.sort_unstable();
    out.dedup();
    out
}

/// Whether a failed file was refused outright (a 400 or "unsupported" from the relay), which a
/// retry won't change.
fn e_is_refusal<T>(result: &Result<T>) -> bool {
    matches!(result, Err(e) if { let s = format!("{e:#}"); s.contains("400") || s.contains("Unsupported") })
}

/// "Best blend": the average of NOAA GFS, Environment Canada's GEM (NOAA's copy) and NOAA's NBM
/// where it covers the view. Each hour averages the models that have it; the weather code (used
/// for precipitation type) stays GFS's.
fn blend(bounds: (f64, f64, f64, f64), nx: usize, ny: usize, hours: u32) -> futures_util::future::BoxFuture<'static, Result<WxGrid>> {
    use futures_util::FutureExt;
    async move {
        let mut members = vec![GridModel::Gfs, GridModel::Gem];
        if fits(GridModel::Nbm, bounds) {
            members.push(GridModel::Nbm);
        }
        let mut grids = Vec::new();
        for member in &members {
            match fetch_box(bounds, nx, ny, *member, hours).await {
                Ok(grid) => grids.push(grid),
                Err(e) => log::warn!("Blend: {} didn't load: {e:#}", member.credit()),
            }
        }
        ensure!(!grids.is_empty(), "None of the blend's models loaded");
        let mut base = grids.remove(0);
        let nodes = base.nx * base.ny;
        let times = base.times.clone();
        for (v, layer) in base.data.iter_mut().enumerate() {
            if v == Var::Code as usize {
                continue;
            }
            for (t, time) in times.iter().enumerate() {
                let others: Vec<(&WxGrid, usize)> = grids.iter().filter_map(|g| g.times.iter().position(|x| x == time).map(|k| (g, k))).collect();
                for k in 0..nodes {
                    let i = t * nodes + k;
                    let (mut sum, mut n) = if layer[i].is_finite() { (layer[i], 1.0) } else { (0.0, 0.0) };
                    for (g, tt) in &others {
                        if let Some(x) = g.data.get(v).and_then(|d| d.get(tt * nodes + k)).filter(|x| x.is_finite()) {
                            sum += x;
                            n += 1.0;
                        }
                    }
                    if n > 0.0 {
                        layer[i] = sum / n;
                    }
                }
            }
        }
        base.model = GridModel::Blend;
        Ok(base)
    }
    .boxed()
}

/// The WMO weather code the categorical type, rate (in/h) and cloud (%) describe, so the
/// precipitation-type logic treats NOAA and Open-Meteo hours alike.
fn weather_code(rate: f32, rain: bool, freezing: bool, pellets: bool, snow: bool, cloud: f32) -> f32 {
    if rate < 0.004 {
        return match cloud {
            c if c < 20.0 => 0.0,
            c if c < 50.0 => 1.0,
            c if c < 85.0 => 2.0,
            _ => 3.0,
        };
    }
    if freezing {
        return if rate < 0.1 { 66.0 } else { 67.0 };
    }
    if pellets {
        return 79.0;
    }
    match (snow, rain) {
        (true, true) => 68.0,
        (true, false) => {
            if rate < 0.04 { 71.0 } else if rate < 0.1 { 73.0 } else { 75.0 }
        }
        _ => {
            if rate < 0.1 { 61.0 } else if rate < 0.3 { 63.0 } else { 65.0 }
        }
    }
}

/// Files done / total for the NOAA grid download in progress (0 total when idle).
static PROGRESS: (std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize) =
    (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));

/// (files done, files total) while a NOAA grid is downloading, for "Loading GFS: 14 of 40".
pub fn progress() -> Option<(usize, usize)> {
    use std::sync::atomic::Ordering;
    let total = PROGRESS.1.load(Ordering::Relaxed);
    (total > 0).then(|| (PROGRESS.0.load(Ordering::Relaxed).min(total), total))
}

/// The map grid for a view (`fetch` in the parent module).
pub(super) async fn fetch(bounds: (f64, f64, f64, f64), model: GridModel, zoom: f64, hours: u32) -> Result<WxGrid> {
    let mut grid = fetch_box(bounds, NOAA_NX, NOAA_NY, model, hours).await?;
    grid.zoom = zoom;
    Ok(grid)
}

/// A grid of `nx` × `ny` nodes over (north, south, west, east) for the next `hours` hours,
/// read from the model's maker (never Open-Meteo). Used by the map grid and the Winter Studio.
pub async fn fetch_box((north, south, west, east): (f64, f64, f64, f64), nx: usize, ny: usize, model: GridModel, hours: u32) -> Result<WxGrid> {
    let bounds = (north, south, west, east);
    let Some(feed) = feed(model) else {
        return blend(bounds, nx, ny, hours).await;
    };
    ensure!(
        fits(model, bounds),
        "Zoom in: {} covers {}",
        model.credit(),
        match model {
            GridModel::Nbm => "the continental U.S. in views up to about 15° by 20°",
            GridModel::Nam => "North America",
            _ => "the continental U.S. in views up to about 20° by 30°",
        }
    );
    ensure!(nx >= 2 && ny >= 2, "grid needs at least 2 × 2 nodes");
    let points = node_points(bounds, nx, ny);
    let timeout = std::time::Duration::from_secs(60);
    let now = chrono::Utc::now().timestamp();
    let run = match feed {
        Feed::Relay(_) => {
            // Worked out here (the relay's model-run route can time out).
            let run = cycle_run(now);
            // ICON reaches 7 days only from its 00 and 12 UTC runs.
            if model == GridModel::Icon { run - run.rem_euclid(12 * 3600) } else { run }
        }
        _ => latest_run(model, feed, hours, timeout).await?,
    };
    // Start one hour back, like the point forecasts, so "now" is inside the grid.
    let first = ((now - run).div_euclid(3600) - 1).max(1);
    let last = last_lead(model, first, hours);
    let leads = leads(model, first, last);
    // DWD ICON comes only through the relay, which may refuse it. Ask for one file first: a
    // refused ICON load used to send ~170 requests at once and freeze the app for seconds. The
    // file is cached, so the full load reuses it.
    // A refusal is remembered for 30 minutes (launch still asked twice, from the model
    // comparison and the map), so nothing asks again until the relay may have changed.
    if matches!(feed, Feed::Relay("icon")) {
        static REFUSED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        const MSG: &str = "DWD ICON maps aren't served by the relay yet; pick another model";
        if REFUSED_AT.lock().ok().and_then(|t| *t).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1800)) {
            return Err(anyhow!(MSG));
        }
        if let Some(&lead) = leads.first() {
            let probe = fetch_file(feed, run, lead, bounds, timeout).await;
            if e_is_refusal(&probe) {
                if let Ok(mut t) = REFUSED_AT.lock() {
                    *t = Some(std::time::Instant::now());
                }
                let e = probe.err().unwrap_or_else(|| anyhow!("refused"));
                return Err(e.context(MSG));
            }
        }
    }
    {
        use std::sync::atomic::Ordering;
        PROGRESS.0.store(0, Ordering::Relaxed);
        PROGRESS.1.store(leads.len(), Ordering::Relaxed);
    }
    let outcomes: Vec<(i64, Result<HashMap<F, Vec<f32>>>)> = stream::iter(leads.clone())
        .map(|lead| {
            let points = points.clone();
            async move {
                // A busy server (503) or a NOMADS throttle fails one file now and then: try it
                // again after a short wait before giving up on it. A decode error is not retried.
                let mut result = Err(anyhow!("not fetched"));
                for (attempt, wait) in [0u64, 3, 8, 15].into_iter().enumerate() {
                    if wait > 0 {
                        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                    }
                    match fetch_file(feed, run, lead, bounds, timeout).await {
                        Ok(bytes) => {
                            let points = points.clone();
                            result = tokio::task::spawn_blocking(move || decode(&bytes, &points)).await.map_err(anyhow::Error::from).and_then(|r| r);
                            break;
                        }
                        Err(e) => {
                            log::warn!("{} file +{lead} h, try {}: {e:#}", model.credit(), attempt + 1);
                            result = Err(e);
                            // A source that refuses the request outright won't change its mind.
                            if e_is_refusal(&result) {
                                break;
                            }
                        }
                    }
                }
                PROGRESS.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                (lead, result)
            }
        })
        .buffer_unordered(PARALLEL)
        .collect()
        .await;
    PROGRESS.1.store(0, std::sync::atomic::Ordering::Relaxed);
    let mut frames: Vec<(i64, HashMap<F, Vec<f32>>)> = Vec::new();
    let mut first_error = None;
    for (lead, outcome) in outcomes {
        match outcome {
            Ok(frame) => frames.push((lead, frame)),
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    frames.sort_by_key(|(lead, _)| *lead);
    accumulate(&mut frames);
    // An older relay ignores fields=grid and sends only the precipitation fields.
    if frames.len() != leads.len() && first_error.as_ref().is_some_and(|e| e.to_string().contains("no 2 m temperature")) {
        return Err(anyhow!("The relay is older than this app: update OpenWX Relay so NOAA map grids get every field"));
    }
    // A gap would be filled by interpolation and hide a real change, so the grid keeps only the
    // unbroken run of files from the first one: if a later file still failed after its retries,
    // the map ends at the hour before it instead of showing nothing at all.
    let unbroken = leads.iter().zip(frames.iter()).take_while(|(want, (got, _))| *want == got).count();
    if unbroken < 2 {
        let missing = leads.len() - frames.len();
        return Err(first_error.unwrap_or_else(|| anyhow!("missing files")).context(format!("{missing} of {} NOAA {} files failed", leads.len(), model.label())));
    }
    let last = if unbroken < leads.len() {
        let end = leads[unbroken - 1];
        log::warn!("NOAA {} grid ends at +{end} h: {} of {} files failed ({:#})", model.label(), leads.len() - frames.len(), leads.len(), first_error.as_ref().map(|e| e.to_string()).unwrap_or_default());
        frames.truncate(unbroken);
        end
    } else {
        last
    };
    build(model, run, first, last, &frames, nx, ny, (north, south, west, east))
}

/// Assemble the hourly grid from the downloaded files.
fn build(model: GridModel, run: i64, first: i64, last: i64, frames: &[(i64, HashMap<F, Vec<f32>>)], nx: usize, ny: usize, (north, south, west, east): (f64, f64, f64, f64)) -> Result<WxGrid> {
    let hours: Vec<i64> = (first..=last).collect();
    let nt = hours.len();
    let nodes = nx * ny;
    // Value of a field at absolute hour `h` and node `p`: linear between the bracketing files;
    // `step` takes the file at or after `h` instead (precipitation type).
    let value = |field: F, h: i64, p: usize, step: bool| -> f32 {
        let at = frames.partition_point(|(lead, _)| *lead < h);
        let get = |k: usize| frames.get(k).and_then(|(_, f)| f.get(&field)).and_then(|v| v.get(p)).copied().unwrap_or(f32::NAN);
        match frames.get(at) {
            Some((lead, _)) if *lead == h || step || at == 0 => get(at),
            Some((b, _)) => {
                let (a, _) = &frames[at - 1];
                let w = (h - a) as f32 / (b - a) as f32;
                get(at - 1) * (1.0 - w) + get(at) * w
            }
            None => get(frames.len() - 1),
        }
    };
    let k_to_f = |k: f32| (k - 273.15) * 1.8 + 32.0;
    let mph = 2.236_94f32;
    let speed_dir = |u: f32, v: f32| ((u.hypot(v) * mph), (f32::atan2(-u, -v).to_degrees() + 360.0) % 360.0);
    let mut data = vec![vec![0f32; nt * nodes]; VARS];
    let typed = frames.iter().any(|(_, f)| f.contains_key(&F::Rain) || f.contains_key(&F::Snow));
    for p in 0..nodes {
        let mut s = NodeSeries::default();
        let mut ext: Vec<(Var, Vec<f32>)> = [Var::Cape, Var::T850, Var::Td850, Var::T700, Var::T500, Var::Omega700, Var::Z850, Var::Z500, Var::FreezingLevel, Var::SoilTemp, Var::SoilMoist]
            .into_iter()
            .map(|v| (v, Vec::with_capacity(nt)))
            .collect();
        for &h in &hours {
            let temp = k_to_f(value(F::T2, h, p, false));
            let (wind, dir) = speed_dir(value(F::U10, h, p, false), value(F::V10, h, p, false));
            let cloud = value(F::Cloud, h, p, false);
            // Liquid in the hour ending at `h`, inches (APCP is kg/m², i.e. mm).
            let rate = ((value(F::Apcp, h, p, false) - value(F::Apcp, h - 1, p, false)) / 25.4).max(0.0);
            let rate = if rate.is_finite() { rate } else { 0.0 };
            let flag = |f: F| value(f, h, p, true) > 0.5;
            let (rain, freezing, pellets, snow) = if typed {
                (flag(F::Rain), flag(F::Freezing), flag(F::Pellets), flag(F::Snow))
            } else {
                // No precipitation type in this model's files (NBM, ICON): snow at or below 33 °F.
                (temp > 33.0, false, false, temp <= 33.0)
            };
            let snow_share = match (snow, rain || freezing || pellets) {
                (true, false) => 1.0,
                (true, true) => 0.5,
                _ => 0.0,
            };
            s.temp.push(temp);
            s.rh.push(value(F::Rh2, h, p, false));
            s.wind.push(wind);
            s.dir.push(dir);
            s.gust.push(value(F::Gust, h, p, false) * mph);
            s.pres.push(value(F::Mslp, h, p, false) / 100.0);
            s.cloud.push(cloud);
            s.precip.push(rate);
            // The grid keeps snowfall at 7:1 (as Open-Meteo sends it); 10:1 and Kuchera totals are
            // derived from it.
            s.snow.push(rate * snow_share * 7.0);
            s.code.push(weather_code(rate, rain, freezing, pellets, snow, cloud));
            let t850 = k_to_f(value(F::T850, h, p, false));
            let (ws850, wd850) = speed_dir(value(F::U850, h, p, false), value(F::V850, h, p, false));
            let (ws500, wd500) = speed_dir(value(F::U500, h, p, false), value(F::V500, h, p, false));
            s.ws850.push(ws850);
            s.wd850.push(wd850);
            s.ws500.push(ws500);
            s.wd500.push(wd500);
            for (var, series) in ext.iter_mut() {
                series.push(match var {
                    Var::Cape => value(F::Cape, h, p, false),
                    Var::T850 => t850,
                    Var::Td850 => dew_point_f(t850, value(F::Rh850, h, p, false)),
                    Var::T700 => k_to_f(value(F::T700, h, p, false)),
                    Var::T500 => k_to_f(value(F::T500, h, p, false)),
                    // Omega (Pa/s, sinking positive) to microbars per second, rising positive.
                    Var::Omega700 => -value(F::W700, h, p, false) * 10.0,
                    Var::Z850 => value(F::Z850, h, p, false),
                    Var::Z500 => value(F::Z500, h, p, false),
                    Var::FreezingLevel => value(F::ZFreeze, h, p, false),
                    Var::SoilTemp => k_to_f(value(F::SoilT, h, p, false)),
                    _ => value(F::SoilW, h, p, false),
                });
            }
        }
        s.ext = std::mem::take(&mut ext);
        fill_node(&mut data, (nt, nx, ny), (p / nx, p % nx), &s, true);
    }
    // Air-quality layers stay missing until `add_air_quality` fills them.
    for var in [Var::Aqi, Var::Pm25] {
        data[var as usize].fill(f32::NAN);
    }
    Ok(WxGrid {
        north,
        south,
        west,
        east,
        nx,
        ny,
        times: hours.iter().map(|h| run + h * 3600).collect(),
        data,
        fetched_at: chrono::Utc::now().timestamp(),
        extended: has_upper_air(model),
        air: false,
        zoom: 0.0,
        model,
        derived: Default::default(),
        analysis: Default::default(),
    })
}

/// Fill the air-quality layers from NOAA's air quality forecast guidance (`grid::air_quality`).
/// Fetched on the coarse 10 × 6 grid to keep the requests small, then
/// interpolated to the nodes.
pub(super) async fn add_air_quality(grid: &mut WxGrid) {
    let coarse = node_points((grid.north, grid.south, grid.west, grid.east), NX, NY);
    let Some(series) = air_quality(&coarse, &grid.times).await else { return };
    let (nx, ny, nt) = (grid.nx, grid.ny, grid.hours());
    for j in 0..ny {
        for i in 0..nx {
            let gx = i as f32 / (nx - 1) as f32 * (NX - 1) as f32;
            let gy = j as f32 / (ny - 1) as f32 * (NY - 1) as f32;
            let (i0, j0) = (gx.floor() as usize, gy.floor() as usize);
            let (i1, j1) = ((i0 + 1).min(NX - 1), (j0 + 1).min(NY - 1));
            let (fx, fy) = (gx - i0 as f32, gy - j0 as f32);
            for (slot, var) in [(0, Var::Aqi), (1, Var::Pm25)] {
                for t in 0..nt {
                    let c = |jj: usize, ii: usize| series[jj * NX + ii][slot][t];
                    let v = (c(j0, i0) * (1.0 - fx) + c(j0, i1) * fx) * (1.0 - fy) + (c(j1, i0) * (1.0 - fx) + c(j1, i1) * fx) * fy;
                    grid.data[var as usize][(t * ny + j) * nx + i] = v;
                }
            }
        }
    }
    grid.air = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lead_schedule_is_valid_for_gfs() {
        let l = leads(GridModel::Gfs, 8, last_lead(GridModel::Gfs, 8, 170));
        assert_eq!(l.first(), Some(&7));
        assert_eq!(l.last(), Some(&177));
        assert!(l.windows(2).all(|w| w[0] < w[1]));
        // Hourly for the first day.
        assert!((7..=32).all(|h| l.contains(&h)));
        // Past 120 h only files that exist (every 3 h).
        assert!(l.iter().all(|&h| h <= 120 || h % 3 == 0), "{l:?}");
        assert!(l.len() < 80, "{} files", l.len());
    }

    #[test]
    fn weather_codes_match_the_type_rules() {
        assert_eq!(weather_code(0.0, false, false, false, false, 10.0), 0.0);
        assert_eq!(weather_code(0.05, false, true, false, false, 100.0), 66.0);
        assert_eq!(weather_code(0.05, false, false, false, true, 100.0), 73.0);
        assert_eq!(weather_code(0.2, true, false, false, false, 100.0), 63.0);
        assert_eq!(weather_code(0.02, true, false, false, true, 100.0), 68.0);
    }

    #[test]
    fn sampler_interpolates_inside_and_is_missing_outside() {
        // 2 × 2 cells: north-west 0, north-east 1, south-west 2, south-east 3.
        let s = Sampler::new(40.0, -90.0, 2, 2, &[(39.875, -89.875), (41.0, -90.0)]);
        let v = s.sample(&[0.0, 1.0, 2.0, 3.0]);
        assert!((v[0] - 1.5).abs() < 1e-5);
        assert!(v[1].is_nan());
    }

    /// Two consecutive NOMADS "grid" files (`CWX_GFS_GRID_DIR` holds gfs_grid_f009.grib2 and
    /// gfs_grid_f010.grib2 for 35-45°N, 90-80°W).
    #[test]
    fn decodes_real_gfs_grid_files() {
        let Some(dir) = std::env::var_os("CWX_GFS_GRID_DIR").map(std::path::PathBuf::from) else { return };
        let points = node_points((42.0, 37.0, -89.0, -84.0), 6, 4);
        let read = |lead: i64| decode(&std::fs::read(dir.join(format!("gfs_grid_f{lead:03}.grib2"))).unwrap(), &points).unwrap();
        let (a, b) = (read(9), read(10));
        let all = [F::T2, F::Rh2, F::U10, F::V10, F::Gust, F::Mslp, F::Cloud, F::Apcp, F::Rain, F::Freezing, F::Pellets, F::Snow, F::Cape, F::T850, F::T700, F::T500, F::Rh850, F::U850, F::V850, F::U500, F::V500, F::W700, F::Z850, F::Z500, F::ZFreeze, F::SoilT, F::SoilW];
        for f in all {
            let v = a.get(&f).unwrap_or_else(|| panic!("{f:?} missing"));
            // Soil has no value over water (a node sits in Lake Michigan).
            let gaps = v.iter().filter(|x| !x.is_finite()).count();
            let allowed = if matches!(f, F::SoilT | F::SoilW) { 2 } else { 0 };
            assert!(gaps <= allowed, "{f:?} has {gaps} gaps: {v:?}");
        }
        let range = |f: F, lo: f32, hi: f32| assert!(a[&f].iter().filter(|x| x.is_finite()).all(|x| (lo..=hi).contains(x)), "{f:?} out of range: {:?}", a[&f]);
        range(F::T2, 230.0, 320.0);
        range(F::Mslp, 95_000.0, 106_000.0);
        range(F::Z500, 4800.0, 6000.0);
        range(F::Z850, 900.0, 1700.0);
        range(F::SoilT, 250.0, 315.0);
        range(F::SoilW, 0.0, 0.6);
        range(F::Cloud, 0.0, 100.0);
        // The run total never shrinks from one hour to the next.
        assert!(a[&F::Apcp].iter().zip(&b[&F::Apcp]).all(|(x, y)| y >= x));
        let frames = vec![(9, a), (10, b)];
        let grid = build(GridModel::Gfs, 0, 10, 10, &frames, 6, 4, (42.0, 37.0, -89.0, -84.0)).unwrap();
        assert_eq!(grid.hours(), 1);
        let t = grid.data[Var::Temp as usize][0];
        assert!((-40.0..110.0).contains(&t), "{t}");
        assert!(grid.data[Var::Omega700 as usize].iter().all(|w| w.abs() < 200.0));
        eprintln!("T2 {t:.1}F, soil {:.1}F, freezing level {:.0} m", grid.data[Var::SoilTemp as usize][0], grid.data[Var::FreezingLevel as usize][0]);
    }

    /// HRRR (Lambert grid) and GFS files for the same region and hour agree once the HRRR winds
    /// are turned to true north. Files from the relay's model-frame?fields=grid in
    /// CWX_HRRR_GRID_DIR (hrrr-grid.grib2, gfs-grid.grib2).
    #[test]
    fn hrrr_lambert_grid_matches_gfs() {
        let Some(dir) = std::env::var_os("CWX_HRRR_GRID_DIR").map(std::path::PathBuf::from) else { return };
        let points = node_points((40.5, 37.5, -89.5, -84.5), 8, 5);
        let hrrr = decode(&std::fs::read(dir.join("hrrr-grid.grib2")).unwrap(), &points).unwrap();
        let gfs = decode(&std::fs::read(dir.join("gfs-grid.grib2")).unwrap(), &points).unwrap();
        for f in [F::T2, F::Rh2, F::U10, F::V10, F::Gust, F::Mslp, F::Cloud, F::Apcp, F::Rain, F::Freezing, F::Pellets, F::Snow, F::Cape] {
            let v = hrrr.get(&f).unwrap_or_else(|| panic!("HRRR {f:?} missing"));
            assert!(v.iter().all(|x| x.is_finite()), "HRRR {f:?} has gaps: {v:?}");
        }
        let mean_abs = |f: F| hrrr[&f].iter().zip(&gfs[&f]).map(|(a, b)| (a - b).abs()).sum::<f32>() / points.len() as f32;
        assert!(mean_abs(F::T2) < 4.0, "T2 differs by {} K", mean_abs(F::T2));
        assert!(mean_abs(F::Mslp) < 400.0, "MSLP differs by {} Pa", mean_abs(F::Mslp));
        // Wind direction agrees where the wind is not light (a wrong rotation shows up here).
        let dir = |u: f32, v: f32| f32::atan2(-u, -v).to_degrees();
        let diffs: Vec<f32> = (0..points.len())
            .filter(|&p| hrrr[&F::U10][p].hypot(hrrr[&F::V10][p]) > 3.0 && gfs[&F::U10][p].hypot(gfs[&F::V10][p]) > 3.0)
            .map(|p| {
                let d = (dir(hrrr[&F::U10][p], hrrr[&F::V10][p]) - dir(gfs[&F::U10][p], gfs[&F::V10][p])).rem_euclid(360.0);
                d.min(360.0 - d)
            })
            .collect();
        if !diffs.is_empty() {
            let mean = diffs.iter().sum::<f32>() / diffs.len() as f32;
            assert!(mean < 35.0, "wind directions differ by {mean}° on average");
        }
        eprintln!("HRRR vs GFS: T2 {:.2} K, MSLP {:.0} Pa, wind dir {:?}", mean_abs(F::T2), mean_abs(F::Mslp), diffs.iter().sum::<f32>() / diffs.len().max(1) as f32);
    }

    #[test]
    fn lambert_wind_rotation() {
        // HRRR: both standard parallels 38.5° N, central meridian 97.5° W.
        let n = cone_constant(38.5, 38.5);
        assert!((n - 38.5f64.to_radians().sin()).abs() < 1e-12);
        // On the central meridian the grid is north-up: nothing turns.
        let (e, nn) = earth_wind(3.0, 4.0, -97.5, -97.5, n);
        assert!((e - 3.0).abs() < 1e-5 && (nn - 4.0).abs() < 1e-5);
        // East of it the grid's +y leans east of north, so a grid-north wind gains an east part;
        // the speed never changes.
        let (e, nn) = earth_wind(0.0, 10.0, -85.0, -97.5, n);
        assert!(e > 0.0 && ((e * e + nn * nn).sqrt() - 10.0).abs() < 1e-4, "{e} {nn}");
        assert!(fits(GridModel::Hrrr, (41.0, 37.0, -90.0, -84.0)));
        assert!(!fits(GridModel::Hrrr, (50.0, 25.0, -125.0, -67.0)));
        assert!(fits(GridModel::Ecmwf, (41.0, 37.0, -90.0, -84.0)));
        assert!(fits(GridModel::Nam, (41.0, 37.0, -90.0, -84.0)));
        assert!(!fits(GridModel::Nbm, (50.0, 25.0, -125.0, -67.0)));
    }

    /// A short live grid for one model, with sane surface values.
    fn live_check(model: GridModel) {
        let grid = crate::net::runtime().block_on(fetch_box((40.0, 37.0, -88.0, -85.0), 6, 4, model, 12)).unwrap_or_else(|e| panic!("{model:?}: {e:#}"));
        assert_eq!(grid.model, model);
        let t = grid.time_index(0.0);
        let temp = grid.sample(Var::Temp, t, 38.5, -86.5).unwrap();
        assert!((-40.0..120.0).contains(&temp), "{model:?} temp {temp}");
        let wind = grid.sample(Var::Wind, t, 38.5, -86.5).unwrap();
        assert!((0.0..120.0).contains(&wind), "{model:?} wind {wind}");
        let rh = grid.sample(Var::Rh, t, 38.5, -86.5).unwrap();
        assert!((0.0..=100.5).contains(&rh), "{model:?} rh {rh}");
        eprintln!("{model:?}: {} hours, temp {temp:.1}F wind {wind:.1} mph rh {rh:.0}%", grid.hours());
    }

    /// CWXB-58: RAP read straight from NOMADS (hourly runs), with its winds and MSLMA pressure.
    #[test]
    #[ignore = "downloads live RAP files from NOAA"]
    fn live_rap_grid() {
        live_check(GridModel::Rap);
        let grid = crate::net::runtime().block_on(fetch_box((40.0, 37.0, -88.0, -85.0), 6, 4, GridModel::Rap, 12)).unwrap();
        let p = grid.sample(Var::Pressure, grid.time_index(0.0), 38.5, -86.5).unwrap();
        assert!((950.0..1060.0).contains(&p), "RAP pressure {p} hPa");
        // Run no more than 3 hours old (hourly runs; the relay's would be 6+).
        let age = chrono::Utc::now().timestamp() - grid.times[0];
        eprintln!("RAP first hour {} h ago, pressure {p:.1} hPa", age / 3600);
    }

    /// CWXB-58: RRFS 3 km CONUS (in place of the retired NAM 3 km), read by byte range.
    #[test]
    #[ignore = "downloads live RRFS 3 km files from NOAA"]
    fn live_rrfs3_grid() {
        live_check(GridModel::Rrfs3);
    }

    #[test]
    #[ignore = "downloads live RRFS files from NOAA"]
    fn live_rrfs_grid() {
        live_check(GridModel::Nam);
    }

    #[test]
    #[ignore = "downloads live GEM files from NOAA"]
    fn live_gem_grid() {
        live_check(GridModel::Gem);
    }

    #[test]
    #[ignore = "downloads live ECMWF open data"]
    fn live_ecmwf_grid() {
        live_check(GridModel::Ecmwf);
    }

    #[test]
    #[ignore = "downloads live NBM files from NOAA through the relay"]
    fn live_nbm_grid() {
        live_check(GridModel::Nbm);
    }

    #[test]
    fn leads_land_on_published_hours() {
        for model in [GridModel::Gem, GridModel::Ecmwf, GridModel::Nam, GridModel::Nbm] {
            let first = 5;
            let l = leads(model, first, last_lead(model, first, 170));
            assert!(l.windows(2).all(|w| w[0] < w[1]), "{model:?} {l:?}");
            assert!(l.iter().all(|&h| h % step_at(model, h) == 0), "{model:?} {l:?}");
            assert!(*l.last().unwrap() <= max_lead(model));
        }
    }

    #[test]
    fn buckets_become_run_totals() {
        let frame = |bucket: f32, from: f32| HashMap::from([(F::ApcpBucket, vec![bucket]), (F::ApcpFrom, vec![from])]);
        let mut frames = vec![(3, HashMap::from([(F::Apcp, vec![1.0])])), (6, frame(2.0, 3.0)), (9, frame(1.0, 6.0))];
        accumulate(&mut frames);
        assert_eq!(frames[1].1[&F::Apcp], vec![3.0]);
        assert_eq!(frames[2].1[&F::Apcp], vec![4.0]);
    }

    #[test]
    fn ecmwf_spans_cut_back_to_records() {
        let wanted = [(0u64, 3u64), (10, 13), (100, 103)];
        let spans = coalesce(&wanted, 8);
        assert_eq!(spans, vec![(0, 13), (100, 103)]);
        let file: Vec<u8> = (0..=103u8).collect();
        let parts: Vec<((u64, u64), bytes::Bytes)> = spans.iter().map(|&(a, b)| ((a, b), bytes::Bytes::copy_from_slice(&file[a as usize..=b as usize]))).collect();
        assert_eq!(cut_records(&parts, &wanted).unwrap(), vec![0, 1, 2, 3, 10, 11, 12, 13, 100, 101, 102, 103]);
        let index = "{\"levtype\": \"sfc\", \"param\": \"2t\", \"_offset\": 50, \"_length\": 5}\n{\"levtype\": \"pl\", \"param\": \"t\", \"_offset\": 0, \"_length\": 50}\n{\"levtype\": \"sfc\", \"param\": \"msl\", \"_offset\": 10, \"_length\": 5}";
        assert_eq!(ecmwf_ranges(index), vec![(10, 14), (50, 54)]);
    }

    #[test]
    fn multipart_ranges_join() {
        let body = b"--XYZ\r\nContent-Range: bytes 0-3/9\r\n\r\nGRIB\r\n--XYZ\r\nContent-Range: bytes 5-8/9\r\n\r\n7777\r\n--XYZ--\r\n";
        assert_eq!(multipart_body("multipart/byteranges; boundary=XYZ", body).unwrap(), b"GRIB7777");
    }

    #[test]
    #[ignore = "downloads live GFS files from NOAA through the relay"]
    fn live_gfs_grid() {
        let grid = crate::net::runtime().block_on(fetch_box((42.0, 37.0, -89.0, -84.0), 12, 8, GridModel::Gfs, 30)).unwrap();
        let t = grid.time_index(0.0);
        let temp = grid.sample(Var::Temp, t, 39.0, -86.5).unwrap();
        assert!((-40.0..120.0).contains(&temp), "{temp}");
        assert!(grid.sample(Var::Pressure, t, 39.0, -86.5).is_some_and(|p| (950.0..1060.0).contains(&p)));
        assert!(grid.sample(Var::SoilTemp, t, 39.0, -86.5).is_some_and(f32::is_finite));
        eprintln!("hours {} temp {temp:.1}F", grid.hours());
    }
}
