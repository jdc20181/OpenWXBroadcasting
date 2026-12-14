//! NOAA MRMS (Multi-Radar Multi-Sensor) maps for graphics, read straight from NOAA
//! (`mrms.ncep.noaa.gov/2D/<product>/MRMS_<product>.latest.grib2.gz`, no relay):
//!
//! - Hail swath: `MESH_Max_1440min`, the largest estimated hail size in the past 24 hours (mm).
//! - Rotation tracks: `RotationTrack1440min`, the strongest low-level rotation (0-2 km azimuthal
//!   shear, s⁻¹) in the past 24 hours.
//! - Radar rain estimate: `MultiSensor_QPE_{24,48,72}H_Pass2`, gauge-corrected radar rain (mm).
//!
//! The files are CONUS 0.01° grids (about 24 million cells), so they're not kept whole: values
//! stream out of the GRIB decoder and only the box around home is sampled.
//!
//! A risk-map layer spec is `mrms:hail`, `mrms:rotation` or `mrms:rain:24` (24 / 48 / 72).
//!
//! `mrms:obs:mtd` / `mrms:obs:7` (and 2, 3, 14, 30 days) are observed rain from the NWS
//! precipitation analysis (gauges + radar, `nws_precip.rs`): month to date and storm totals.

use anyhow::{ensure, Context, Result};

use super::chance_map::{cached, Field, Lookup};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Hail,
    Rotation,
    Rain(u32),
    /// Observed rain from the NWS precipitation analysis (month to date or the last N days).
    Obs(super::nws_precip::Period),
    /// WPC 7-day rain forecast (QPF), `mrms:wpc:7` (wpc_qpf.rs).
    Qpf7,
    /// Radar coverage gaps (CWXB-176), `mrms:coverage`: height of the lowest radar beam (0.5°)
    /// above each point from the nearest-covering NEXRAD, thousands of feet. Computed locally.
    Coverage,
}

impl Product {
    pub fn parse(spec: &str) -> Option<Product> {
        let mut parts = spec.trim().strip_prefix("mrms:")?.split(':').map(str::trim);
        Some(match parts.next()? {
            "hail" => Product::Hail,
            "rotation" => Product::Rotation,
            "wpc" => Product::Qpf7,
            "coverage" => Product::Coverage,
            "obs" => Product::Obs(super::nws_precip::Period::parse(parts.next().unwrap_or("mtd"))?),
            "rain" => Product::Rain(match parts.next().and_then(|h| h.parse::<u32>().ok()).unwrap_or(24) {
                0..=36 => 24,
                37..=60 => 48,
                _ => 72,
            }),
            _ => return None,
        })
    }

    pub fn file(self) -> String {
        match self {
            Product::Hail => "MESH_Max_1440min".into(),
            Product::Rotation => "RotationTrack1440min".into(),
            Product::Rain(h) => format!("MultiSensor_QPE_{h:02}H_Pass2"),
            Product::Obs(p) => format!("nws_precip_{}", p.spec()),
            Product::Qpf7 => "wpc_qpf_168h".into(),
            Product::Coverage => "radar_coverage".into(),
        }
    }

    pub fn url(self) -> String {
        let f = self.file();
        format!("https://mrms.ncep.noaa.gov/2D/{f}/MRMS_{f}.latest.grib2.gz")
    }

    /// File value → shown value: hail and rain inches; rotation stays s⁻¹.
    fn convert(self, v: f32) -> f32 {
        match self {
            Product::Hail | Product::Rain(_) => v / 25.4,
            Product::Rotation | Product::Obs(_) | Product::Qpf7 | Product::Coverage => v,
        }
    }

    pub fn title(self) -> String {
        match self {
            Product::Hail => "Hail in the Past 24 Hours".into(),
            Product::Rotation => "Rotation Tracks, Past 24 Hours".into(),
            Product::Rain(h) => format!("Radar Rain Estimate, Past {h} Hours"),
            Product::Obs(super::nws_precip::Period::MonthToDate) => "Rain So Far This Month".into(),
            Product::Obs(super::nws_precip::Period::Days(1)) => "Rain in the Past Day".into(),
            Product::Obs(super::nws_precip::Period::Days(n)) => format!("Rain in the Past {n} Days"),
            Product::Qpf7 => "Rain Forecast, Next 7 Days".into(),
            Product::Coverage => "Radar Coverage: How High the Radar Sees".into(),
        }
    }

    /// Band floors (shown units) and their legend labels, lowest first.
    pub fn bands(self) -> (&'static [f32], &'static [&'static str]) {
        match self {
            Product::Hail => (&[0.5, 0.75, 1.0, 1.5, 2.0, 2.75], &["0.5\" (marble)", "0.75\" (penny)", "1\" (quarter)", "1.5\" (ping pong)", "2\" (hen egg)", "2.75\"+ (baseball)"]),
            // Azimuthal shear: about 0.004 s⁻¹ is notable, 0.01+ strong (NSSL rotation-track guidance).
            Product::Rotation => (&[0.004, 0.006, 0.008, 0.010, 0.013], &["Weak", "Moderate", "Strong", "Very strong", "Intense"]),
            Product::Rain(_) => (&[0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0], &["0.1\"", "0.25\"", "0.5\"", "1\"", "2\"", "3\"", "4\"", "6\"+"]),
            Product::Obs(super::nws_precip::Period::Days(n)) if n <= 3 => (&[0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0], &["0.1\"", "0.25\"", "0.5\"", "1\"", "2\"", "3\"", "4\"", "6\"+"]),
            Product::Coverage => (&[0.0, 3.0, 6.0, 10.0, 14.0], &["Under 3,000 ft (good)", "3,000-6,000 ft", "6,000-10,000 ft", "10,000-14,000 ft", "Over 14,000 ft (gap)"]),
            Product::Obs(_) | Product::Qpf7 => (&[0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0], &["0.25\"", "0.5\"", "1\"", "2\"", "3\"", "4\"", "6\"", "8\"+"]),
        }
    }

    pub fn colors(self) -> &'static [&'static str] {
        match self {
            Product::Hail => &["#7DE0F2", "#3FB1E6", "#3C7BE0", "#9B59D9", "#E0479E", "#F2394A"],
            Product::Rotation => &["#F2E35B", "#F5B23F", "#EE7A2F", "#DC3B2C", "#A3168F"],
            Product::Coverage => &["#2E9E5B", "#9CCB4A", "#F2C641", "#EE8A33", "#D93B3B"],
            Product::Rain(_) | Product::Obs(_) | Product::Qpf7 => &["#B8E6B0", "#7CCB72", "#3AA54A", "#2B7FD6", "#3256B8", "#7A3FB5", "#C2389E", "#E8457A"],
        }
    }

    pub fn band(self, v: f32) -> Option<usize> {
        let (floors, _) = self.bands();
        floors.iter().rposition(|f| v.is_finite() && v >= *f)
    }

    /// A town's value for its tag (empty under the first band).
    pub fn value_label(self, v: f32) -> String {
        if self.band(v).is_none() {
            return String::new();
        }
        match self {
            Product::Hail | Product::Rain(_) | Product::Obs(_) | Product::Qpf7 => format!("{v:.1}\""),
            Product::Coverage => format!("{:.0},000 ft", v.max(0.0).round()),
            Product::Rotation => self.bands().1[self.band(v).unwrap_or(0)].to_string(),
        }
    }
}

/// Field for a product over a box (cached; MRMS updates every 2 minutes, so 10 minutes is fresh).
pub fn lookup(product: Product, bbox: (f64, f64, f64, f64)) -> Lookup {
    let key = format!("mrms:{}@{:.2},{:.2},{:.2},{:.2}", product.file(), bbox.0, bbox.1, bbox.2, bbox.3);
    if product == Product::Coverage {
        return cached(key, 86_400, async move { Ok(coverage_field(bbox)) });
    }
    if product == Product::Qpf7 {
        // WPC updates the 7-day QPF a few times a day.
        return cached(key, 3 * 3600, async move { super::wpc_qpf::fetch(bbox).await });
    }
    if let Product::Obs(period) = product {
        // The NWS analysis is daily (12Z): an hour is fresh.
        return cached(key, 3600, async move { super::nws_precip::fetch(period, bbox).await });
    }
    cached(key, 600, async move { fetch(product, bbox).await })
}

async fn fetch(product: Product, bbox: (f64, f64, f64, f64)) -> Result<Field> {
    let gz = super::chance_map::get(&product.url(), None).await.with_context(|| product.url())?;
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(&gz[..]).take(256 * 1024 * 1024).read_to_end(&mut bytes)?;
        crop(&bytes, product, bbox)
    })
    .await?
}

/// Which source cell each node takes on a regular lat/lon grid (first point north-west, rows
/// running south): (cell index, node index), sorted by cell.
pub fn crop_taps(north: f64, west: f64, step: f64, ni: usize, nj: usize, points: &[(f64, f64)]) -> Vec<(usize, usize)> {
    let mut taps: Vec<(usize, usize)> = points
        .iter()
        .enumerate()
        .filter_map(|(n, &(lat, lon))| {
            let i = ((lon.rem_euclid(360.0) - west.rem_euclid(360.0)) / step).round();
            let j = ((north - lat) / step).round();
            (i >= 0.0 && j >= 0.0 && (i as usize) < ni && (j as usize) < nj).then(|| (j as usize * ni + i as usize, n))
        })
        .collect();
    taps.sort_unstable();
    taps
}

fn crop(bytes: &[u8], product: Product, bbox: (f64, f64, f64, f64)) -> Result<Field> {
    let message = grib::from_reader(std::io::Cursor::new(bytes))?;
    let (_, field) = message.iter().next().context("MRMS file has no records")?;
    let t = field.identification().ref_time_unchecked();
    let valid = chrono::NaiveDate::from_ymd_opt(t.year as i32, t.month as u32, t.day as u32)
        .and_then(|d| d.and_hms_opt(t.hour as u32, t.minute as u32, t.second as u32))
        .context("MRMS time is invalid")?
        .and_utc()
        .timestamp();
    let grib::GridDefinitionTemplateValues::Template0(spec) = grib::GridDefinitionTemplateValues::try_from(field.grid_def())? else {
        anyhow::bail!("MRMS file is not on a lat/lon grid");
    };
    let g = &spec.lat_lon.grid;
    let (ni, nj) = (g.ni as usize, g.nj as usize);
    let step = spec.lat_lon.i_direction_inc as f64 * 1e-6;
    ensure!(ni > 1 && nj > 1 && step > 0.0, "MRMS grid is empty");
    let (north, west) = (g.first_point_lat as f64 * 1e-6, g.first_point_lon as f64 * 1e-6);
    let (nx, ny, points) = Field::nodes(bbox);
    let taps = crop_taps(north, west, step, ni, nj, &points);
    let mut values = vec![f32::NAN; nx * ny];
    let decoder = grib::Grib2SubmessageDecoder::from(field)?;
    let mut next = 0;
    for (k, v) in decoder.dispatch()?.enumerate() {
        while next < taps.len() && taps[next].0 == k {
            // MRMS marks no-coverage with negative values (-1 missing, -3 no coverage).
            values[taps[next].1] = if v.is_finite() && v >= 0.0 { product.convert(v) } else { f32::NAN };
            next += 1;
        }
        if next >= taps.len() {
            break;
        }
    }
    ensure!(values.iter().any(|v| v.is_finite()), "MRMS has no coverage here");
    let hours = match product {
        Product::Rain(h) => i64::from(h),
        _ => 24,
    };
    Ok(Field { bbox, nx, ny, values, run: valid, start: valid - hours * 3600, end: valid })
}

/// Height (thousands of feet above the radar) of the centre of a 0.5° beam at `range_km`,
/// with the standard 4/3 effective earth radius.
pub fn beam_height_kft(range_km: f64) -> f64 {
    let ka = 4.0 / 3.0 * 6371.0;
    let el = 0.5f64.to_radians();
    let h_km = (range_km * range_km + ka * ka + 2.0 * range_km * ka * el.sin()).sqrt() - ka;
    h_km * 3.280_84
}

/// Lowest beam height at each node from the NEXRAD sites (the lowest of all radars).
pub fn coverage_field(bbox: (f64, f64, f64, f64)) -> super::chance_map::Field {
    let (nx, ny, points) = super::chance_map::Field::nodes(bbox);
    let values = points
        .iter()
        .map(|&(lat, lon)| {
            crate::data::NEXRAD_SITES
                .iter()
                .map(|(_, _, slat, slon)| beam_height_kft(crate::map::geo::haversine_km(lat, lon, *slat, *slon)))
                .fold(f64::MAX, f64::min) as f32
        })
        .collect();
    let now = chrono::Utc::now().timestamp();
    super::chance_map::Field { bbox, nx, ny, values, run: now, start: now, end: now }
}

/// Bindings for a document with an MRMS map: `mrms.title`, `.legend1`…, `.time`, `.date`,
/// `.home`, `.source`.
pub fn bindings(spec_text: &str, settings: &crate::config::Settings) -> Vec<(String, String)> {
    use chrono::TimeZone;
    let Some(p) = Product::parse(spec_text) else { return Vec::new() };
    let mut out = vec![
        ("mrms.title".to_string(), p.title()),
        ("mrms.source".to_string(), match p {
            Product::Obs(_) => "Source: NWS precipitation analysis (gauges + radar)".to_string(),
            Product::Qpf7 => "Source: NOAA Weather Prediction Center".to_string(),
            Product::Coverage => "Source: NWS NEXRAD sites; standard beam model (0.5°, 4/3 earth radius)".to_string(),
            _ => "Source: NOAA MRMS (radar estimate)".to_string(),
        }),
        ("mrms.time".to_string(), String::new()),
        ("mrms.date".to_string(), String::new()),
        ("mrms.home".to_string(), "--".to_string()),
    ];
    let home = (settings.home.lat, settings.home.lon);
    let Some(bbox) = crate::gfx::riskmap::region_bbox(home) else { return out };
    if let Lookup::Ready(f) = lookup(p, bbox) {
        if let Some(t) = chrono::Local.timestamp_opt(f.end, 0).single() {
            out[2].1 = if p == Product::Coverage {
                "Lowest radar beam (0.5° tilt)".to_string()
            } else if p == Product::Qpf7 {
                format!("Through {}", t.format("%A"))
            } else if settings.clock_24h {
                format!("As of {}", t.format("%a %H:%M"))
            } else {
                format!("As of {}", t.format("%a %-I:%M %p"))
            };
            out[3].1 = t.format("%Y-%m-%d").to_string();
        }
        out[4].1 = f.at(home.1, home.0).map(|v| p.value_label(v)).filter(|s| !s.is_empty()).unwrap_or_else(|| "None".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_and_files() {
        assert_eq!(Product::parse("mrms:hail"), Some(Product::Hail));
        assert_eq!(Product::parse("mrms:rain:48"), Some(Product::Rain(48)));
        assert_eq!(Product::parse("mrms:rain"), Some(Product::Rain(24)));
        assert_eq!(Product::parse("hail:1"), None);
        assert_eq!(Product::parse("mrms:obs:mtd"), Some(Product::Obs(crate::gfx::nws_precip::Period::MonthToDate)));
        assert_eq!(Product::parse("mrms:obs:7"), Some(Product::Obs(crate::gfx::nws_precip::Period::Days(7))));
        assert_eq!(Product::parse("mrms:obs:8"), None);
        assert_eq!(Product::Obs(crate::gfx::nws_precip::Period::MonthToDate).value_label(2.34), "2.3\"");
        assert!(Product::Rain(72).url().ends_with("/2D/MultiSensor_QPE_72H_Pass2/MRMS_MultiSensor_QPE_72H_Pass2.latest.grib2.gz"));
        assert!(Product::Hail.url().ends_with("/2D/MESH_Max_1440min/MRMS_MESH_Max_1440min.latest.grib2.gz"));
    }

    #[test]
    fn beam_height_grows_with_range() {
        assert!(beam_height_kft(0.0).abs() < 0.01);
        // r sin(0.5°) + r² / (2 · 4/3 · R): about 2,400 ft at 60 km and 9,500 ft at 160 km.
        assert!((2.2..2.7).contains(&beam_height_kft(60.0)), "{}", beam_height_kft(60.0));
        assert!((9.0..10.0).contains(&beam_height_kft(160.0)), "{}", beam_height_kft(160.0));
        assert_eq!(Product::parse("mrms:coverage"), Some(Product::Coverage));
        assert_eq!(Product::Coverage.value_label(4.4), "4,000 ft");
    }

    #[test]
    fn bands_and_labels() {
        assert_eq!(Product::Hail.band(0.3), None);
        assert_eq!(Product::Hail.band(1.0), Some(2));
        assert_eq!(Product::Hail.band(4.0), Some(5));
        assert_eq!(Product::Rotation.band(0.0105), Some(3));
        assert_eq!(Product::Hail.value_label(1.26), "1.3\"");
        assert_eq!(Product::Hail.value_label(0.2), "");
        assert_eq!(Product::Rotation.value_label(0.007), "Moderate");
        for p in [Product::Hail, Product::Rotation, Product::Rain(24), Product::Obs(crate::gfx::nws_precip::Period::MonthToDate), Product::Obs(crate::gfx::nws_precip::Period::Days(3))] {
            assert_eq!(p.bands().0.len(), p.colors().len());
            assert_eq!(p.bands().0.len(), p.bands().1.len());
        }
    }

    #[test]
    fn crop_taps_index_the_grid() {
        // MRMS CONUS: 7000 x 3500 at 0.01°, first point 54.995 N, 230.005 E (-129.995).
        let taps = crop_taps(54.995, 230.005, 0.01, 7000, 3500, &[(38.395, -86.935), (60.0, -86.0), (38.395, -129.995)]);
        assert_eq!(taps.len(), 2);
        // (54.995 - 38.395) / 0.01 = 1660 rows; (273.065 - 230.005) / 0.01 = 4306 columns.
        assert!(taps.contains(&(1660 * 7000 + 4306, 0)));
        assert!(taps.contains(&(1660 * 7000, 2)));
        assert!(taps.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    /// Live check (run with --ignored; network): hail, rotation and 24-h rain around the default
    /// home; prints the largest value in the box.
    #[test]
    #[ignore]
    fn live_mrms_fields() {
        let home = (38.39, -86.93);
        let bbox = (home.1 - 1.6, home.0 - 1.25, home.1 + 1.6, home.0 + 1.25);
        for p in [Product::Hail, Product::Rotation, Product::Rain(24)] {
            match crate::net::runtime().block_on(fetch(p, bbox)) {
                Ok(f) => println!("{:?}: max {:.4}, finite {}/{}, valid {}", p, f.values.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max), f.values.iter().filter(|v| v.is_finite()).count(), f.values.len(), f.end),
                Err(e) => println!("{p:?}: {e:#}"),
            }
        }
    }
}
