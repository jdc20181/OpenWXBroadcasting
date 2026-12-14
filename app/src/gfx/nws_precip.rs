//! NWS precipitation analysis (gauges + radar, the "AHPS" / water.noaa.gov daily analysis) for
//! observed-rain maps: month to date and the last N days, read straight from NOAA:
//! `water.noaa.gov/resources/downloads/precip/stageIV/YYYY/MM/DD/nws_precip_<period>_YYYYMMDD_conus.tif`.
//!
//! The files are small GeoTIFFs (1121 x 881 HRAP cells, about 4.8 km): four float bands
//! (observed inches, PRISM normal, departure, percent of normal), 256 x 256 tiles, deflate with
//! horizontal differencing (predictor 2 on the 32-bit words), on the NOAA HRAP polar stereographic grid (true at 60° N,
//! centred on 105° W, sphere radius 6,371,200 m). This module reads the observed band with a
//! small TIFF reader (no GDAL) and samples it onto the lat/lon nodes the map renderer uses.

use std::io::Read;

use anyhow::{anyhow, bail, ensure, Context, Result};

use super::chance_map::Field;

/// Which accumulation period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Period {
    /// Since the 1st of the month.
    MonthToDate,
    /// The last N days (1, 2, 3, 4, 5, 6, 7, 10, 14, 30, 60, 90).
    Days(u32),
}

impl Period {
    pub fn parse(s: &str) -> Option<Period> {
        match s.trim() {
            "mtd" | "month" => Some(Period::MonthToDate),
            d => {
                let n: u32 = d.trim_end_matches('d').parse().ok()?;
                [1, 2, 3, 4, 5, 6, 7, 10, 14, 30, 60, 90].contains(&n).then_some(Period::Days(n))
            }
        }
    }

    pub fn spec(self) -> String {
        match self {
            Period::MonthToDate => "mtd".into(),
            Period::Days(n) => n.to_string(),
        }
    }

    /// The file's period word.
    fn word(self) -> String {
        match self {
            Period::MonthToDate => "mtd".into(),
            Period::Days(1) => "1day".into(),
            Period::Days(n) => format!("last{n}days"),
        }
    }

    /// The file for the analysis day `date` (24 hours ending 12Z that day).
    pub fn url(self, date: chrono::NaiveDate) -> String {
        format!(
            "https://water.noaa.gov/resources/downloads/precip/stageIV/{}/nws_precip_{}_{}_conus.tif",
            date.format("%Y/%m/%d"),
            self.word(),
            date.format("%Y%m%d")
        )
    }
}

// ---- HRAP projection ---------------------------------------------------------------------------

const R: f64 = 6_371_200.0;
const LON0: f64 = -105.0;
const TRUE_LAT: f64 = 60.0;

/// (x, y) metres on the HRAP polar stereographic plane for (lat, lon) degrees.
pub fn hrap_xy(lat: f64, lon: f64) -> (f64, f64) {
    let (lat, dlon) = (lat.to_radians(), (lon - LON0).to_radians());
    let rho = R * lat.cos() * (1.0 + TRUE_LAT.to_radians().sin()) / (1.0 + lat.sin());
    (rho * dlon.sin(), -rho * dlon.cos())
}

// ---- A small GeoTIFF reader --------------------------------------------------------------------

/// One float band of a GeoTIFF: values row by row from the top, and where its top-left corner and
/// cell size sit on the map plane.
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
    /// Plane coordinates of the top-left corner of cell (0, 0), and the cell size (metres).
    pub origin: (f64, f64),
    pub cell: (f64, f64),
    pub nodata: f32,
}

impl Raster {
    /// The value at a plane point (nearest cell), None outside or missing.
    pub fn at_xy(&self, x: f64, y: f64) -> Option<f32> {
        let col = ((x - self.origin.0) / self.cell.0).floor();
        let row = ((self.origin.1 - y) / self.cell.1).floor();
        if col < 0.0 || row < 0.0 || col >= self.width as f64 || row >= self.height as f64 {
            return None;
        }
        let v = self.values[row as usize * self.width + col as usize];
        (v.is_finite() && v > self.nodata * 0.5 && v > -1.0e30).then_some(v)
    }
}

struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}

impl Tiff<'_> {
    fn u16(&self, o: usize) -> Result<u16> {
        let s: [u8; 2] = self.b.get(o..o + 2).ok_or_else(|| anyhow!("short TIFF"))?.try_into()?;
        Ok(if self.le { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) })
    }
    fn u32(&self, o: usize) -> Result<u32> {
        let s: [u8; 4] = self.b.get(o..o + 4).ok_or_else(|| anyhow!("short TIFF"))?.try_into()?;
        Ok(if self.le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
    }
    fn f64(&self, o: usize) -> Result<f64> {
        let s: [u8; 8] = self.b.get(o..o + 8).ok_or_else(|| anyhow!("short TIFF"))?.try_into()?;
        Ok(if self.le { f64::from_le_bytes(s) } else { f64::from_be_bytes(s) })
    }
}

/// A tag's values as numbers (SHORT, LONG and DOUBLE; ASCII tags are skipped).
fn tag_values(t: &Tiff, entry: usize) -> Result<(u16, Vec<f64>)> {
    let tag = t.u16(entry)?;
    let kind = t.u16(entry + 2)?;
    let count = t.u32(entry + 4)? as usize;
    let size = match kind {
        3 => 2,
        4 => 4,
        12 => 8,
        _ => return Ok((tag, Vec::new())),
    };
    let at = if size * count <= 4 { entry + 8 } else { t.u32(entry + 8)? as usize };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = at + i * size;
        out.push(match kind {
            3 => t.u16(o)? as f64,
            4 => t.u32(o)? as f64,
            _ => t.f64(o)?,
        });
    }
    Ok((tag, out))
}

/// Undo TIFF predictor 3 (floating point) for one row of `w` 32-bit samples: undo the byte
/// differencing, then put each value's four byte planes back together (big-endian order).
fn unpredict_float_row(row: &mut [u8], w: usize) -> Vec<f32> {
    for i in 1..row.len() {
        row[i] = row[i].wrapping_add(row[i - 1]);
    }
    (0..w).map(|i| f32::from_be_bytes([row[i], row[w + i], row[2 * w + i], row[3 * w + i]])).collect()
}

/// Read band `band` (0-based) of a tiled, deflated, float GeoTIFF with separate planes, as the
/// NWS precipitation analysis files are.
pub fn read_band(bytes: &[u8], band: usize) -> Result<Raster> {
    ensure!(bytes.len() > 8, "not a TIFF");
    let le = match &bytes[..2] {
        b"II" => true,
        b"MM" => false,
        _ => bail!("not a TIFF"),
    };
    let t = Tiff { b: bytes, le };
    ensure!(t.u16(2)? == 42, "not a classic TIFF");
    let ifd = t.u32(4)? as usize;
    let n = t.u16(ifd)? as usize;
    let mut tags = std::collections::HashMap::new();
    for i in 0..n {
        let (tag, values) = tag_values(&t, ifd + 2 + i * 12)?;
        tags.insert(tag, values);
    }
    let one = |tag: u16| tags.get(&tag).and_then(|v| v.first().copied()).ok_or_else(|| anyhow!("TIFF tag {tag} missing"));
    let (width, height) = (one(256)? as usize, one(257)? as usize);
    let (tw, th) = (one(322)? as usize, one(323)? as usize);
    ensure!(one(259)? as u32 == 8 || one(259)? as u32 == 32946, "only deflate TIFFs are read");
    let predictor = tags.get(&317).and_then(|v| v.first().copied()).unwrap_or(1.0) as u32;
    let planar = tags.get(&284).and_then(|v| v.first().copied()).unwrap_or(1.0) as u32;
    let bands = tags.get(&277).and_then(|v| v.first().copied()).unwrap_or(1.0) as usize;
    ensure!(planar == 2 || bands == 1, "interleaved multi-band TIFFs are not read");
    ensure!(band < bands, "band {band} of {bands}");
    let offsets = tags.get(&324).ok_or_else(|| anyhow!("no tile offsets"))?;
    let counts = tags.get(&325).ok_or_else(|| anyhow!("no tile sizes"))?;
    let scale = tags.get(&33550).ok_or_else(|| anyhow!("no cell size"))?;
    let tie = tags.get(&33922).ok_or_else(|| anyhow!("no tie point"))?;
    ensure!(scale.len() >= 2 && tie.len() >= 6, "bad georeference");
    let (across, down) = (width.div_ceil(tw), height.div_ceil(th));
    let per_plane = across * down;
    ensure!(offsets.len() >= per_plane * (band + 1), "tile table too short");
    let mut values = vec![f32::NAN; width * height];
    for ty in 0..down {
        for tx in 0..across {
            let k = band * per_plane + ty * across + tx;
            let (off, len) = (offsets[k] as usize, counts[k] as usize);
            let raw = bytes.get(off..off + len).ok_or_else(|| anyhow!("tile outside the file"))?;
            let mut data = Vec::with_capacity(tw * th * 4);
            flate2::read::ZlibDecoder::new(raw).take((tw * th * 4) as u64 + 16).read_to_end(&mut data).context("tile inflate")?;
            ensure!(data.len() >= tw * th * 4, "short tile");
            for r in 0..th {
                let row = &mut data[r * tw * 4..(r + 1) * tw * 4];
                let word = |c: &[u8]| if le { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) };
                let line: Vec<f32> = if predictor == 3 {
                    unpredict_float_row(row, tw)
                } else if predictor == 2 {
                    // Horizontal differencing on the raw 32-bit words (libtiff horAcc32).
                    let mut acc = 0u32;
                    row.chunks_exact(4).map(|c| {
                        acc = acc.wrapping_add(word(c));
                        f32::from_bits(acc)
                    }).collect()
                } else {
                    row.chunks_exact(4).map(|c| if le { f32::from_le_bytes([c[0], c[1], c[2], c[3]]) } else { f32::from_be_bytes([c[0], c[1], c[2], c[3]]) }).collect()
                };
                let y = ty * th + r;
                if y >= height {
                    break;
                }
                for (c, v) in line.into_iter().enumerate() {
                    let x = tx * tw + c;
                    if x < width {
                        values[y * width + x] = v;
                    }
                }
            }
        }
    }
    let nodata = -3.0e38;
    Ok(Raster { width, height, values, origin: (tie[3] - tie[0] * scale[0], tie[4] + tie[1] * scale[1]), cell: (scale[0], scale[1]), nodata })
}

/// The observed-rain field for `period` around `bbox`, from the newest analysis NOAA has
/// published (today's, else up to three days back). Values are inches.
pub async fn fetch(period: Period, bbox: (f64, f64, f64, f64)) -> Result<Field> {
    let today = chrono::Utc::now().date_naive();
    let mut last_err = anyhow!("no NWS precipitation analysis found");
    for back in 0..4 {
        let date = today - chrono::Duration::days(back);
        let url = period.url(date);
        let bytes = match super::chance_map::get(&url, None).await {
            Ok(b) => b,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let field = tokio::task::spawn_blocking(move || -> Result<Field> {
            let raster = read_band(&bytes, 0)?;
            Ok(sample(&raster, bbox, date))
        })
        .await??;
        return Ok(field);
    }
    Err(last_err)
}

/// Sample a raster onto the renderer's lat/lon nodes; `end` is 12Z on the analysis day.
pub fn sample(raster: &Raster, bbox: (f64, f64, f64, f64), date: chrono::NaiveDate) -> Field {
    let (nx, ny, points) = Field::nodes(bbox);
    let values = points.iter().map(|&(lat, lon)| {
        let (x, y) = hrap_xy(lat, lon);
        raster.at_xy(x, y).map(|v| v.max(0.0)).unwrap_or(f32::NAN)
    }).collect();
    let end = date.and_hms_opt(12, 0, 0).map(|t| t.and_utc().timestamp()).unwrap_or(0);
    Field { bbox, nx, ny, values, run: end, start: end, end }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_and_urls() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        assert_eq!(Period::parse("mtd"), Some(Period::MonthToDate));
        assert_eq!(Period::parse("7"), Some(Period::Days(7)));
        assert_eq!(Period::parse("8"), None);
        assert_eq!(Period::MonthToDate.url(d), "https://water.noaa.gov/resources/downloads/precip/stageIV/2026/12/11/nws_precip_mtd_20261211_conus.tif");
        assert!(Period::Days(7).url(d).ends_with("/nws_precip_last7days_20261211_conus.tif"));
        assert!(Period::Days(1).url(d).ends_with("/nws_precip_1day_20261211_conus.tif"));
    }

    #[test]
    fn hrap_matches_the_grid() {
        // Southern Indiana lands near column 775, row 428 of the CONUS file (origin
        // -1904912.11, -3423783.70 at 4762.5 m), well inside its 1121 x 881 cells.
        let (x, y) = hrap_xy(38.39, -86.93);
        let col = (x + 1_904_912.11) / 4762.5;
        let row = (-3_423_783.70 - y) / 4762.5;
        assert!((770.0..781.0).contains(&col), "col {col}");
        assert!((420.0..436.0).contains(&row), "row {row}");
    }

    #[test]
    fn float_predictor_round_trip() {
        // Encode [1.5, -2.25, 0.0] the way TIFF predictor 3 does, then decode.
        let vals = [1.5f32, -2.25, 0.0];
        let w = vals.len();
        let mut planes = vec![0u8; w * 4];
        for (i, v) in vals.iter().enumerate() {
            for (b, byte) in v.to_be_bytes().iter().enumerate() {
                planes[b * w + i] = *byte;
            }
        }
        let mut diff = planes.clone();
        for i in (1..diff.len()).rev() {
            diff[i] = diff[i].wrapping_sub(diff[i - 1]);
        }
        assert_eq!(unpredict_float_row(&mut diff, w), vals);
    }

    /// Live renders (network, --ignored; CWX_OBS_PNG_DIR set): the three observed-rain templates
    /// with today's NOAA analysis around the default home.
    #[test]
    #[ignore]
    fn render_obs_samples() {
        let Some(dir) = std::env::var_os("CWX_OBS_PNG_DIR").map(std::path::PathBuf::from) else { return };
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        let home = (settings.home.lat, settings.home.lon);
        let bbox = crate::gfx::riskmap::region_bbox(home).expect("county outlines (run the app once to cache them)");
        for key in ["rain_month_to_date", "rain_last7days", "rain_storm_total", "rain_forecast_7day", "tropical_rain_map", "radar_coverage"] {
            let doc = crate::gfx::templates::build(key).expect("template");
            let spec = doc.layers.iter().find_map(|l| match &l.kind {
                crate::gfx::model::LayerKind::RiskMap { spec } => Some(spec.clone()),
                _ => None,
            }).expect("map layer");
            let product = crate::gfx::mrms_map::Product::parse(&spec).expect("obs spec");
            // The shared cache doesn't fetch under cfg(test): fetch here and put the field in.
            let field = match product {
                crate::gfx::mrms_map::Product::Obs(period) => crate::net::runtime().block_on(fetch(period, bbox)).expect("live NWS analysis"),
                crate::gfx::mrms_map::Product::Qpf7 => crate::net::runtime().block_on(crate::gfx::wpc_qpf::fetch(bbox)).expect("live WPC QPF"),
                crate::gfx::mrms_map::Product::Coverage => crate::gfx::mrms_map::coverage_field(bbox),
                other => panic!("not an NWS / WPC spec: {other:?}"),
            };
            let cache_key = format!("mrms:{}@{:.2},{:.2},{:.2},{:.2}", product.file(), bbox.0, bbox.1, bbox.2, bbox.3);
            crate::gfx::chance_map::insert_key(cache_key, field);
            let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{key}.png")), crate::ops::pixmap_png(&pm).unwrap()).unwrap();
        }
    }

    /// Live check (network, --ignored): month-to-date rain at the default home, and the map box.
    #[test]
    #[ignore]
    fn live_month_to_date() {
        let bbox = (-88.5, 37.2, -85.4, 39.6);
        let f = crate::net::runtime().block_on(fetch(Period::MonthToDate, bbox)).unwrap();
        let finite: Vec<f32> = f.values.iter().copied().filter(|v| v.is_finite()).collect();
        println!("nodes {}x{}, finite {}, max {:.2}\", home {:?}", f.nx, f.ny, finite.len(), finite.iter().copied().fold(0.0, f32::max), f.at(-86.93, 38.39));
        assert!(finite.len() > f.values.len() / 2);
    }
}
